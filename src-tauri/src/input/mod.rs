use std::{
    collections::{HashSet, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

const EXPECTED_EVENT_TTL: Duration = Duration::from_millis(250);

/// How often the pointer of the remote computer moves one step towards the
/// position that the network reported.
const POINTER_SMOOTH_INTERVAL: Duration = Duration::from_millis(8);
/// The part of the remaining distance that a single step covers.
const POINTER_SMOOTH_FACTOR: f64 = 0.5;
/// The largest distance that a single step may cover.
const POINTER_SMOOTH_MAX_STEP: f64 = 80.0;
/// A distance that is larger than this is covered at once. A jump of this
/// size is not the result of a slow packet but of a pointer that was moved
/// to another screen.
const POINTER_SMOOTH_JUMP: f64 = 240.0;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum NativeInputEvent {
    PointerMoved {
        x: f64,
        y: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        delta_x: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        delta_y: Option<f64>,
    },
    PointerButton {
        button: String,
        pressed: bool,
    },
    Wheel {
        delta_x: i64,
        delta_y: i64,
    },
    Key {
        code: String,
        pressed: bool,
        /// The character that the key produced on the sending computer. It is
        /// replayed as an explicit character so that the input method of the
        /// receiving computer cannot turn the key stroke into a composition.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        character: Option<String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlatformPermission {
    pub accessibility: bool,
    pub input_monitoring: bool,
    pub requires_action: bool,
    pub help_text: String,
}

pub struct InputBridge {
    enabled: AtomicBool,
    installed: AtomicBool,
    #[cfg(target_os = "macos")]
    cursor_hidden: AtomicBool,
    injected_events: Mutex<VecDeque<(Instant, NativeInputEvent)>>,
    /// Keys whose press was injected together with its character. Such a
    /// press already carries its own release, so the separate release event
    /// of the peer is dropped.
    character_keys: Mutex<HashSet<String>>,
    /// How long the handling of a captured event took. The numbers show
    /// whether the system keeps up with the mouse: a handler that needs
    /// longer than the interval between two mouse events makes the system
    /// merge them, and the pointer on the other computer then moves in
    /// jumps.
    tap_timing: Mutex<TapTiming>,
    /// Follows the pointer position that the other computer reported.
    pointer_smoother: Mutex<PointerSmoother>,
}

/// The state of the pointer that follows the other computer.
///
/// The two computers are seldom connected by a wire. One packet that arrives
/// late makes the pointer jump, and the cursor of the user stutters. The
/// smoother walks towards the reported position in small steps, which lets
/// the following packets hide the delay of a single one.
#[derive(Debug, Default)]
struct PointerSmoother {
    /// The place where the pointer is right now.
    current: Option<(f64, f64)>,
    /// The place that the other computer reported last.
    target: Option<(f64, f64)>,
    /// True while the pointer already stands on the reported position.
    settled: bool,
}

#[derive(Debug, Default)]
struct TapTiming {
    events: u64,
    total: Duration,
    slowest: Duration,
    slow_events: u64,
    reported_at: Option<Instant>,
}

impl TapTiming {
    /// Records the duration of one handled event and writes a summary to the
    /// log every few seconds.
    fn record(&mut self, elapsed: Duration) {
        self.events += 1;
        self.total += elapsed;
        if elapsed > self.slowest {
            self.slowest = elapsed;
        }
        if elapsed > Duration::from_millis(1) {
            self.slow_events += 1;
        }
        let now = Instant::now();
        let due = self
            .reported_at
            .is_none_or(|reported| now.duration_since(reported) >= Duration::from_secs(2));
        if due {
            self.reported_at = Some(now);
            let average = if self.events == 0 {
                Duration::ZERO
            } else {
                self.total / self.events as u32
            };
            tracing::debug!(
                events = self.events,
                average_micros = average.as_micros() as u64,
                slowest_micros = self.slowest.as_micros() as u64,
                slow_events = self.slow_events,
                "input tap statistics"
            );
            self.events = 0;
            self.total = Duration::ZERO;
            self.slowest = Duration::ZERO;
            self.slow_events = 0;
        }
    }
}

impl InputBridge {
    pub fn new() -> Arc<Self> {
        let bridge = Arc::new(Self {
            enabled: AtomicBool::new(false),
            installed: AtomicBool::new(false),
            #[cfg(target_os = "macos")]
            cursor_hidden: AtomicBool::new(false),
            injected_events: Mutex::new(VecDeque::new()),
            character_keys: Mutex::new(HashSet::new()),
            tap_timing: Mutex::new(TapTiming::default()),
            pointer_smoother: Mutex::new(PointerSmoother::default()),
        });
        bridge.start_pointer_smoother();
        bridge
    }

    /// Moves the pointer of the remote computer in small steps towards the
    /// position that the network reported.
    fn start_pointer_smoother(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        let _ = std::thread::Builder::new()
            .name("inputmesh-pointer-smoother".into())
            .spawn(move || {
                while let Some(bridge) = weak.upgrade() {
                    std::thread::sleep(POINTER_SMOOTH_INTERVAL);
                    bridge.step_pointer();
                }
            });
    }

    /// Moves the pointer one step towards the reported position.
    fn step_pointer(&self) {
        let Some(next) = self.next_pointer_step() else {
            return;
        };
        self.inject_pointer_now(next.0, next.1);
    }

    /// Calculates the place where the pointer goes next.
    fn next_pointer_step(&self) -> Option<(f64, f64)> {
        let mut smoother = self.pointer_smoother.lock();
        let target = smoother.target?;
        if smoother.settled {
            return None;
        }
        let Some(current) = smoother.current else {
            // The first position after the start has no predecessor, so the
            // pointer goes there at once.
            smoother.current = Some(target);
            smoother.settled = true;
            return Some(target);
        };
        let delta_x = target.0 - current.0;
        let delta_y = target.1 - current.1;
        let distance = (delta_x * delta_x + delta_y * delta_y).sqrt();
        if distance < 0.5 {
            smoother.current = Some(target);
            smoother.settled = true;
            return Some(target);
        }
        let scale = if distance > POINTER_SMOOTH_JUMP {
            1.0
        } else {
            (distance * POINTER_SMOOTH_FACTOR).min(POINTER_SMOOTH_MAX_STEP) / distance
        };
        let next = (current.0 + delta_x * scale, current.1 + delta_y * scale);
        smoother.current = Some(next);
        if (next.0 - target.0).abs() < 0.5 && (next.1 - target.1).abs() < 0.5 {
            smoother.settled = true;
        }
        Some(next)
    }

    /// Puts the pointer onto the reported position at once.
    ///
    /// A button or a wheel must act on the place that the user sees, so the
    /// remaining distance is covered before the event is sent.
    fn flush_pointer(&self) {
        let target = {
            let mut smoother = self.pointer_smoother.lock();
            match smoother.target {
                Some(target) => {
                    smoother.current = Some(target);
                    smoother.settled = true;
                    Some(target)
                }
                None => None,
            }
        };
        if let Some(target) = target {
            self.inject_pointer_now(target.0, target.1);
        }
    }

    /// Sends a pointer position to the system without the smoother.
    fn inject_pointer_now(&self, x: f64, y: f64) {
        let event = NativeInputEvent::PointerMoved {
            x,
            y,
            delta_x: None,
            delta_y: None,
        };
        {
            let mut expected = self.injected_events.lock();
            prune_expected(&mut expected);
            expected.push_back((Instant::now(), event.clone()));
        }
        let Some(rdev_event) = to_rdev(&event) else {
            return;
        };
        if let Err(error) = rdev::simulate(&rdev_event) {
            tracing::warn!(?error, "could not move the pointer");
        }
    }

    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Release);
    }

    /// Hides the controller's local macOS cursor while its logical pointer is
    /// on a remote screen. The atomic guard keeps CoreGraphics' hide/show
    /// counter balanced across repeated focus messages. The caller dispatches
    /// this method to the macOS main thread after the event-tap callback.
    #[cfg(target_os = "macos")]
    pub fn set_cursor_hidden(&self, hidden: bool) {
        let previous = self.cursor_hidden.swap(hidden, Ordering::AcqRel);
        if previous == hidden {
            return;
        }
        let result = unsafe {
            if hidden {
                CGDisplayHideCursor(CGMainDisplayID())
            } else {
                CGDisplayShowCursor(CGMainDisplayID())
            }
        };
        if result != 0 {
            self.cursor_hidden.store(previous, Ordering::Release);
            tracing::warn!(hidden, result, "could not update local cursor visibility");
        }
    }

    #[cfg(not(target_os = "macos"))]
    pub fn set_cursor_hidden(&self, _hidden: bool) {}

    /// Installs the operating-system input tap once. The handler returns true
    /// only while an event must be withheld from the local desktop.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    pub fn install(
        self: &Arc<Self>,
        handler: Arc<dyn Fn(NativeInputEvent) -> bool + Send + Sync + 'static>,
        emergency_handler: Arc<dyn Fn() + Send + Sync + 'static>,
    ) -> Result<(), String> {
        if self.installed.swap(true, Ordering::AcqRel) {
            return Ok(());
        }
        if query_permission().requires_action {
            self.installed.store(false, Ordering::Release);
            return Err("系统尚未授予辅助功能/输入监控权限".into());
        }

        let bridge = self.clone();
        let (started_tx, started_rx) = std::sync::mpsc::sync_channel::<Result<(), String>>(1);
        std::thread::Builder::new()
            .name("inputmesh-input-tap".into())
            .spawn(move || {
                let pressed_keys = Mutex::new(HashSet::new());
                let startup_signal = Mutex::new(Some(started_tx));
                let callback_bridge = bridge.clone();
                let result = rdev::grab(move |event| {
                    if let Some(signal) = startup_signal.lock().take() {
                        let _ = signal.send(Ok(()));
                    }
                    if event.is_synthetic {
                        return Some(event);
                    }
                    let Some(native) = from_rdev(&event) else {
                        return Some(event);
                    };

                    if let NativeInputEvent::Key {
                        code,
                        pressed,
                        character,
                    } = &native
                    {
                        tracing::debug!(
                            %code,
                            %pressed,
                            character = character.as_deref().unwrap_or_default(),
                            "captured key"
                        );
                    }

                    if callback_bridge.consume_injected(&native) {
                        return Some(event);
                    }

                    let mut pressed = pressed_keys.lock();
                    update_pressed_keys(&native, &mut pressed);
                    if is_emergency_release(&native, &pressed) {
                        callback_bridge.enabled.store(false, Ordering::Release);
                        emergency_handler();
                        return Some(event);
                    }
                    drop(pressed);

                    let started = Instant::now();
                    let suppress =
                        callback_bridge.enabled.load(Ordering::Acquire) && handler(native);
                    let elapsed = started.elapsed();
                    let mut timing = callback_bridge.tap_timing.lock();
                    {
                        timing.record(elapsed);
                    }
                    if suppress { None } else { Some(event) }
                });
                if let Err(error) = result {
                    bridge.installed.store(false, Ordering::Release);
                    tracing::error!(?error, "global input tap stopped");
                }
            })
            .map_err(|error| {
                self.installed.store(false, Ordering::Release);
                error.to_string()
            })?;

        match started_rx.recv_timeout(Duration::from_millis(350)) {
            Ok(result) => result,
            // A working rdev grab blocks before its first event; no early error
            // is therefore also a successful installation.
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    pub fn install(
        self: &Arc<Self>,
        _handler: Arc<dyn Fn(NativeInputEvent) -> bool + Send + Sync + 'static>,
        _emergency_handler: Arc<dyn Fn() + Send + Sync + 'static>,
    ) -> Result<(), String> {
        Err("InputMesh currently supports input capture on macOS and Windows".into())
    }

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    pub fn inject(&self, event: NativeInputEvent) -> Result<(), String> {
        match &event {
            NativeInputEvent::PointerMoved { x, y, .. } => {
                // The pointer follows the other computer in small steps, so a
                // packet that arrives late does not move it in one jump.
                let mut smoother = self.pointer_smoother.lock();
                let moved = smoother.current.is_none_or(|current| {
                    (current.0 - *x).abs() > 0.5 || (current.1 - *y).abs() > 0.5
                });
                if moved {
                    smoother.settled = false;
                }
                smoother.target = Some((*x, *y));
                return Ok(());
            }
            NativeInputEvent::PointerButton { .. } | NativeInputEvent::Wheel { .. } => {
                // The button has to act on the place that the user sees.
                self.flush_pointer();
            }
            NativeInputEvent::Key { .. } => {}
        }
        if let NativeInputEvent::Key {
            code,
            pressed,
            character,
        } = &event
        {
            if *pressed {
                if let Some(character) = character.as_ref().filter(|text| replays_as_text(text)) {
                    let Some(key) = rdev_key(code) else {
                        return Err("unsupported key".into());
                    };
                    // The character travels with the key stroke. Windows and
                    // macOS deliver it to the focused window without the local
                    // input method interpreting the stroke, which is what
                    // makes a Chinese or Japanese keyboard layout usable on
                    // the other computer.
                    rdev::simulate_key_with_text(key, character.as_str())
                        .map_err(|error| format!("input injection failed: {error:?}"))?;
                    self.character_keys.lock().insert(code.clone());
                    tracing::debug!(%code, %character, "injected key as text");
                    return Ok(());
                }
            } else {
                // A press that was delivered as a character released itself,
                // so the separate release of the peer is dropped.
                let mut keys = self.character_keys.lock();
                if keys.remove(code) {
                    return Ok(());
                }
            }
        }
        if let NativeInputEvent::Key {
            code,
            pressed,
            character,
        } = &event
        {
            tracing::debug!(%code, %pressed, character = character.as_deref().unwrap_or_default(), "injected key");
        }
        let Some(rdev_event) = to_rdev(&event) else {
            return Err("unsupported input event".into());
        };
        {
            let mut expected = self.injected_events.lock();
            prune_expected(&mut expected);
            expected.push_back((Instant::now(), event));
        }
        rdev::simulate(&rdev_event).map_err(|error| format!("input injection failed: {error:?}"))
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    pub fn inject(&self, _event: NativeInputEvent) -> Result<(), String> {
        Err("InputMesh currently supports input injection on macOS and Windows".into())
    }

    fn consume_injected(&self, event: &NativeInputEvent) -> bool {
        let mut expected = self.injected_events.lock();
        prune_expected(&mut expected);
        if let Some(index) = expected
            .iter()
            .position(|(_, candidate)| events_match(candidate, event))
        {
            expected.remove(index);
            true
        } else {
            false
        }
    }
}

fn prune_expected(expected: &mut VecDeque<(Instant, NativeInputEvent)>) {
    while expected
        .front()
        .is_some_and(|(created_at, _)| created_at.elapsed() > EXPECTED_EVENT_TTL)
    {
        expected.pop_front();
    }
}

fn events_match(left: &NativeInputEvent, right: &NativeInputEvent) -> bool {
    match (left, right) {
        (
            NativeInputEvent::PointerMoved {
                x: left_x,
                y: left_y,
                ..
            },
            NativeInputEvent::PointerMoved {
                x: right_x,
                y: right_y,
                ..
            },
        ) => (left_x - right_x).abs() < 1.0 && (left_y - right_y).abs() < 1.0,
        _ => left == right,
    }
}

fn update_pressed_keys(event: &NativeInputEvent, pressed: &mut HashSet<String>) {
    if let NativeInputEvent::Key {
        code,
        pressed: down,
        ..
    } = event
    {
        if *down {
            pressed.insert(code.clone());
        } else {
            pressed.remove(code);
        }
    }
}

fn is_emergency_release(event: &NativeInputEvent, pressed: &HashSet<String>) -> bool {
    matches!(event, NativeInputEvent::Key { code, pressed: true, .. } if code == "Escape")
        && pressed.iter().any(|key| key.starts_with("Control"))
        && pressed
            .iter()
            .any(|key| key.starts_with("Alt") || key == "Option")
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn from_rdev(event: &rdev::Event) -> Option<NativeInputEvent> {
    use rdev::EventType;
    match &event.event_type {
        EventType::MouseMove { x, y } => Some(NativeInputEvent::PointerMoved {
            x: *x,
            y: *y,
            delta_x: event.relative_delta.map(|(x, _)| x as f64),
            delta_y: event.relative_delta.map(|(_, y)| y as f64),
        }),
        EventType::ButtonPress(button) => Some(NativeInputEvent::PointerButton {
            button: enum_name(button)?,
            pressed: true,
        }),
        EventType::ButtonRelease(button) => Some(NativeInputEvent::PointerButton {
            button: enum_name(button)?,
            pressed: false,
        }),
        EventType::Wheel { delta_x, delta_y } => Some(NativeInputEvent::Wheel {
            delta_x: *delta_x,
            delta_y: *delta_y,
        }),
        EventType::KeyPress(key) => Some(NativeInputEvent::Key {
            code: enum_name(key)?,
            pressed: true,
            character: event.character.clone(),
        }),
        EventType::KeyRelease(key) => Some(NativeInputEvent::Key {
            code: enum_name(key)?,
            pressed: false,
            character: event.character.clone(),
        }),
    }
}

/// Parses a key name back into the platform key type.
#[cfg(any(target_os = "macos", target_os = "windows"))]
fn rdev_key(code: &str) -> Option<rdev::Key> {
    serde_json::from_value(serde_json::Value::String(code.to_string())).ok()
}

/// Decides whether a character may be replayed as text.
///
/// Printable characters are sent as text, so that the input method of the
/// other computer does not compose them again. Control characters such as the
/// backspace or the return are sent as the physical key instead: a control
/// character that arrives without its key code is ignored by many windows.
#[cfg(any(target_os = "macos", target_os = "windows"))]
fn replays_as_text(character: &str) -> bool {
    !character.is_empty() && !character.chars().any(char::is_control)
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn to_rdev(event: &NativeInputEvent) -> Option<rdev::EventType> {
    use rdev::EventType;
    match event {
        NativeInputEvent::PointerMoved { x, y, .. } => Some(EventType::MouseMove { x: *x, y: *y }),
        NativeInputEvent::PointerButton { button, pressed } => {
            let button = enum_from_name(button)?;
            Some(if *pressed {
                EventType::ButtonPress(button)
            } else {
                EventType::ButtonRelease(button)
            })
        }
        NativeInputEvent::Wheel { delta_x, delta_y } => Some(EventType::Wheel {
            delta_x: *delta_x,
            delta_y: *delta_y,
        }),
        NativeInputEvent::Key { code, pressed, .. } => {
            let key = enum_from_name(code)?;
            Some(if *pressed {
                EventType::KeyPress(key)
            } else {
                EventType::KeyRelease(key)
            })
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn enum_name<T: Serialize>(value: &T) -> Option<String> {
    serde_json::to_value(value)
        .ok()?
        .as_str()
        .map(ToOwned::to_owned)
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn enum_from_name<T: for<'de> Deserialize<'de>>(value: &str) -> Option<T> {
    serde_json::from_value(serde_json::Value::String(value.to_string())).ok()
}

#[cfg(target_os = "macos")]
#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn CGPreflightListenEventAccess() -> bool;
    fn CGRequestListenEventAccess() -> bool;
    fn CGMainDisplayID() -> u32;
    fn CGDisplayHideCursor(display: u32) -> i32;
    fn CGDisplayShowCursor(display: u32) -> i32;
}

pub fn query_permission() -> PlatformPermission {
    #[cfg(target_os = "macos")]
    {
        // SAFETY: These parameterless CoreGraphics functions are stable system APIs.
        let accessibility = unsafe { AXIsProcessTrusted() };
        // SAFETY: This is a read-only permission preflight call.
        let input_monitoring = unsafe { CGPreflightListenEventAccess() };
        PlatformPermission {
            accessibility,
            input_monitoring,
            requires_action: !(accessibility && input_monitoring),
            help_text: if accessibility && input_monitoring {
                "键鼠权限已就绪".into()
            } else {
                "请在“隐私与安全性”中允许 InputMesh 的辅助功能与输入监控权限".into()
            },
        }
    }

    #[cfg(target_os = "windows")]
    {
        PlatformPermission {
            accessibility: true,
            input_monitoring: true,
            requires_action: false,
            help_text: "键鼠权限已就绪；控制管理员窗口时需以管理员身份运行".into(),
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        PlatformPermission {
            accessibility: false,
            input_monitoring: false,
            requires_action: true,
            help_text: "当前平台尚未实现系统级键鼠权限".into(),
        }
    }
}

pub fn open_permission_settings() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        // This call may show the OS Input Monitoring consent prompt. It is only
        // reached after the user presses the permission button in the app.
        // SAFETY: Parameterless documented CoreGraphics permission request.
        let _ = unsafe { CGRequestListenEventAccess() };
        std::process::Command::new("open")
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
            .spawn()
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    #[cfg(target_os = "windows")]
    {
        Ok(())
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        Err("当前平台尚未提供权限设置入口".into())
    }
}

/// Converts rdev's physical key names to USB HID keyboard usages. Using the
/// physical usage keeps shortcuts stable across different input languages and
/// lets Windows apply its normal keyboard layout on the receiving side.
pub fn key_name_to_hid(name: &str) -> Option<u16> {
    if let Some(letter) = name.strip_prefix("Key") {
        let byte = letter.as_bytes();
        if byte.len() == 1 && byte[0].is_ascii_uppercase() {
            return Some(0x04 + u16::from(byte[0] - b'A'));
        }
    }
    if let Some(number) = name.strip_prefix("Num") {
        let index = number.parse::<u16>().ok()?;
        return match index {
            1..=9 => Some(0x1e + index - 1),
            0 => Some(0x27),
            _ => None,
        };
    }
    if let Some(function) = name.strip_prefix('F')
        && let Ok(index) = function.parse::<u16>()
        && (1..=12).contains(&index)
    {
        return Some(0x3a + index - 1);
    }
    if let Some(number) = name.strip_prefix("Kp")
        && let Ok(index) = number.parse::<u16>()
    {
        return match index {
            1..=9 => Some(0x59 + index - 1),
            0 => Some(0x62),
            _ => None,
        };
    }
    Some(match name {
        "Return" => 0x28,
        "Escape" => 0x29,
        "Backspace" => 0x2a,
        "Tab" => 0x2b,
        "Space" => 0x2c,
        "Minus" => 0x2d,
        "Equal" => 0x2e,
        "LeftBracket" => 0x2f,
        "RightBracket" => 0x30,
        "BackSlash" => 0x31,
        "SemiColon" => 0x33,
        "Quote" => 0x34,
        "BackQuote" => 0x35,
        "Comma" => 0x36,
        "Dot" => 0x37,
        "Slash" => 0x38,
        "CapsLock" => 0x39,
        "PrintScreen" => 0x46,
        "ScrollLock" => 0x47,
        "Pause" => 0x48,
        "Insert" => 0x49,
        "Home" => 0x4a,
        "PageUp" => 0x4b,
        "Delete" => 0x4c,
        "End" => 0x4d,
        "PageDown" => 0x4e,
        "RightArrow" => 0x4f,
        "LeftArrow" => 0x50,
        "DownArrow" => 0x51,
        "UpArrow" => 0x52,
        "NumLock" => 0x53,
        "KpDivide" => 0x54,
        "KpMultiply" => 0x55,
        "KpMinus" => 0x56,
        "KpPlus" => 0x57,
        "KpReturn" => 0x58,
        "KpDelete" => 0x63,
        "IntlBackslash" => 0x64,
        "ControlLeft" => 0xe0,
        "ShiftLeft" => 0xe1,
        "Alt" => 0xe2,
        "MetaLeft" => 0xe3,
        "ControlRight" => 0xe4,
        "ShiftRight" => 0xe5,
        "AltGr" => 0xe6,
        "MetaRight" => 0xe7,
        _ => return None,
    })
}

pub fn hid_to_key_name(usage: u16) -> Option<String> {
    if (0x04..=0x1d).contains(&usage) {
        let letter = char::from(b'A' + u8::try_from(usage - 0x04).ok()?);
        return Some(format!("Key{letter}"));
    }
    if (0x1e..=0x26).contains(&usage) {
        return Some(format!("Num{}", usage - 0x1e + 1));
    }
    if usage == 0x27 {
        return Some("Num0".into());
    }
    if (0x3a..=0x45).contains(&usage) {
        return Some(format!("F{}", usage - 0x3a + 1));
    }
    if (0x59..=0x61).contains(&usage) {
        return Some(format!("Kp{}", usage - 0x59 + 1));
    }
    if usage == 0x62 {
        return Some("Kp0".into());
    }
    Some(
        match usage {
            0x28 => "Return",
            0x29 => "Escape",
            0x2a => "Backspace",
            0x2b => "Tab",
            0x2c => "Space",
            0x2d => "Minus",
            0x2e => "Equal",
            0x2f => "LeftBracket",
            0x30 => "RightBracket",
            0x31 => "BackSlash",
            0x33 => "SemiColon",
            0x34 => "Quote",
            0x35 => "BackQuote",
            0x36 => "Comma",
            0x37 => "Dot",
            0x38 => "Slash",
            0x39 => "CapsLock",
            0x46 => "PrintScreen",
            0x47 => "ScrollLock",
            0x48 => "Pause",
            0x49 => "Insert",
            0x4a => "Home",
            0x4b => "PageUp",
            0x4c => "Delete",
            0x4d => "End",
            0x4e => "PageDown",
            0x4f => "RightArrow",
            0x50 => "LeftArrow",
            0x51 => "DownArrow",
            0x52 => "UpArrow",
            0x53 => "NumLock",
            0x54 => "KpDivide",
            0x55 => "KpMultiply",
            0x56 => "KpMinus",
            0x57 => "KpPlus",
            0x58 => "KpReturn",
            0x63 => "KpDelete",
            0x64 => "IntlBackslash",
            0xe0 => "ControlLeft",
            0xe1 => "ShiftLeft",
            0xe2 => "Alt",
            0xe3 => "MetaLeft",
            0xe4 => "ControlRight",
            0xe5 => "ShiftRight",
            0xe6 => "AltGr",
            0xe7 => "MetaRight",
            _ => return None,
        }
        .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::{
        NativeInputEvent, events_match, hid_to_key_name, is_emergency_release, key_name_to_hid,
        replays_as_text, update_pressed_keys,
    };
    use std::collections::HashSet;

    #[test]
    fn injected_pointer_comparison_allows_subpixel_rounding() {
        assert!(events_match(
            &NativeInputEvent::PointerMoved {
                x: 10.2,
                y: 19.8,
                delta_x: None,
                delta_y: None,
            },
            &NativeInputEvent::PointerMoved {
                x: 10.8,
                y: 20.1,
                delta_x: Some(1.0),
                delta_y: Some(1.0),
            }
        ));
    }

    #[test]
    fn emergency_shortcut_is_detected() {
        let mut keys = HashSet::new();
        update_pressed_keys(
            &NativeInputEvent::Key {
                code: "ControlLeft".into(),
                pressed: true,
                character: None,
            },
            &mut keys,
        );
        update_pressed_keys(
            &NativeInputEvent::Key {
                code: "Alt".into(),
                pressed: true,
                character: None,
            },
            &mut keys,
        );
        let escape = NativeInputEvent::Key {
            code: "Escape".into(),
            pressed: true,
            character: None,
        };
        assert!(is_emergency_release(&escape, &keys));
    }

    #[test]
    fn printable_characters_are_replayed_as_text() {
        assert!(replays_as_text("a"));
        assert!(replays_as_text("你"));
        assert!(replays_as_text(" "));
    }

    #[test]
    fn control_characters_use_the_physical_key() {
        assert!(!replays_as_text("\u{8}"));
        assert!(!replays_as_text("\r"));
        assert!(!replays_as_text("\t"));
        assert!(!replays_as_text(""));
    }

    #[test]
    fn common_keys_round_trip_through_hid_usage() {
        for key in [
            "KeyA",
            "KeyZ",
            "Num0",
            "Num7",
            "F1",
            "F12",
            "Return",
            "LeftArrow",
            "ControlLeft",
            "MetaRight",
            "Kp8",
        ] {
            let usage = key_name_to_hid(key).expect(key);
            assert_eq!(hid_to_key_name(usage).as_deref(), Some(key));
        }
    }
}
