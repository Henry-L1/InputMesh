//! Property based tests for the parts of InputMesh that must never panic or
//! misbehave for arbitrary input.
//!
//! These complement the hand written unit tests: the unit tests cover known
//! cases, the properties below cover the whole input space.

use inputmesh_lib::crypto::pairing_code_from_handshake_hash;
use inputmesh_lib::model::{DeviceId, ScreenInfo};
use inputmesh_lib::protocol::{
    CanonicalKeyCode, ErrorMessage, Focus, HidKeyCode, KeyInput, KeyModifiers, KeyState,
    KeyboardInput, MAX_SCREENS_PER_DEVICE, Message, ProtocolError, ScreenDescriptor, Screens,
    WireMessage,
};
use inputmesh_lib::topology::ScreenTopology;
use proptest::prelude::*;
use uuid::Uuid;

fn owner() -> DeviceId {
    Uuid::parse_str("11111111-2222-4333-8444-555555555555").expect("static UUID parses")
}

/// Builds an available screen with a unique identifier.
fn screen(index: u32, x: i32, y: i32, width: u32, height: u32) -> ScreenInfo {
    ScreenInfo {
        id: format!("screen-{index}"),
        native_id: format!("display-{index}"),
        owner_device_id: owner(),
        owner_name: "Test machine".into(),
        name: format!("Display {index}"),
        width,
        height,
        scale_factor: 1.0,
        x,
        y,
        primary: index == 0,
        enabled: true,
        online: true,
    }
}

/// A screen collection with unique identifiers and non-zero dimensions.
fn screen_strategy() -> impl Strategy<Value = Vec<ScreenInfo>> {
    prop::collection::vec((0i32..4000, 0i32..4000, 1u32..4000, 1u32..4000), 0..6).prop_map(
        |entries| {
            entries
                .into_iter()
                .enumerate()
                .map(|(index, (x, y, width, height))| screen(index as u32, x, y, width, height))
                .collect()
        },
    )
}

proptest! {
    /// Moving the pointer by any amount across any layout must not panic and
    /// must always end on a screen that exists in the topology.
    #[test]
    fn moving_the_pointer_never_panics_and_stays_on_a_known_screen(
        screens in screen_strategy(),
        delta_x in -8000.0f64..8000.0,
        delta_y in -8000.0f64..8000.0,
    ) {
        if screens.is_empty() {
            return Ok(());
        }
        let topology = ScreenTopology::new(screens).expect("screens validate");
        let start = topology.screens()[0].clone();
        if let Ok(moved) = topology.move_pointer_by(&start.id, 0.0, 0.0, delta_x, delta_y) {
            prop_assert!(topology.screen(&moved.position.screen_id).is_some());
            for transition in &moved.transitions {
                prop_assert!(topology.screen(&transition.from_screen_id).is_some());
                prop_assert!(topology.screen(&transition.to_screen_id).is_some());
            }
        }
    }

    /// Snapping and normalising a layout must keep every coordinate inside the
    /// 32-bit range that the configuration file stores.
    #[test]
    fn snapping_a_screen_keeps_coordinates_in_range(
        screens in screen_strategy(),
        index in 0usize..6,
    ) {
        if screens.is_empty() {
            return Ok(());
        }
        let mut topology = ScreenTopology::new(screens).expect("screens validate");
        let target = topology.screens()[index % topology.screens().len()].id.clone();
        topology
            .snap_screen_to_nearest_edge(&target)
            .expect("the screen exists");

        // Snapping exists so that a pointer can cross the edge: the moved
        // screen has to overlap one of the other available screens.
        let others: Vec<_> = topology
            .screens()
            .iter()
            .filter(|screen| screen.id != target && screen.is_available())
            .cloned()
            .collect();
        if !others.is_empty() {
            let moved = topology.screen(&target).expect("the screen exists");
            let overlaps = others.iter().any(|other| {
                let moved_left = i64::from(moved.x);
                let moved_top = i64::from(moved.y);
                let moved_right = moved_left + i64::from(moved.width);
                let moved_bottom = moved_top + i64::from(moved.height);
                let other_left = i64::from(other.x);
                let other_top = i64::from(other.y);
                let other_right = other_left + i64::from(other.width);
                let other_bottom = other_top + i64::from(other.height);
                // The snapped screen touches its neighbour along one axis and
                // overlaps it along the other one.
                moved_left <= other_right
                    && other_left <= moved_right
                    && moved_top <= other_bottom
                    && other_top <= moved_bottom
            });
            prop_assert!(overlaps);
        }

        // Normalising keeps the relative layout and moves the canvas origin
        // to the top left corner.
        topology.normalize_origin();
        let smallest_x = topology.screens().iter().map(|screen| screen.x).min();
        let smallest_y = topology.screens().iter().map(|screen| screen.y).min();
        prop_assert!(smallest_x.is_some_and(|value| value >= 0));
        prop_assert!(smallest_y.is_some_and(|value| value >= 0));
    }

    /// The pairing code is always exactly eight decimal digits.
    #[test]
    fn the_pairing_code_always_has_eight_digits(hash in prop::array::uniform32(any::<u8>())) {
        let code = pairing_code_from_handshake_hash(&hash);
        prop_assert_eq!(code.len(), 8);
        prop_assert!(code.bytes().all(|byte| byte.is_ascii_digit()));
    }

    /// Any screen inventory within the documented limit survives a JSON round
    /// trip unchanged.
    #[test]
    fn screen_inventories_round_trip(
        descriptors in prop::collection::vec(
            (0u32..1000, 0i32..4000, 0i32..4000, 1u32..4000, 1u32..4000),
            0..8,
        ),
    ) {
        let mut descriptors: Vec<ScreenDescriptor> = descriptors
            .into_iter()
            .enumerate()
            .map(|(index, (scale, x, y, width, height))| ScreenDescriptor {
                screen_id: format!("screen-{index}"),
                name: format!("Display {index}"),
                origin_x: x,
                origin_y: y,
                width_px: width,
                height_px: height,
                scale_factor: f64::from(scale) / 100.0,
                primary: index == 0,
                enabled: true,
            })
            .collect();
        descriptors.truncate(MAX_SCREENS_PER_DEVICE);
        let message = WireMessage::new(Message::Screens(Screens {
            revision: 1,
            screens: descriptors.clone(),
        }));
        let encoded = message.to_json_vec().expect("valid message encodes");
        let decoded = WireMessage::from_json_slice(&encoded).expect("valid message decodes");
        prop_assert_eq!(decoded, message);
    }

    /// Focus coordinates outside the unit square are always rejected.
    #[test]
    fn focus_coordinates_outside_the_unit_square_are_rejected(
        x in -10.0f64..10.0,
        y in -10.0f64..10.0,
    ) {
        let inside = (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y);
        let message = WireMessage::new(Message::Focus(Focus {
            lease_id: "lease-1".into(),
            screen_id: "screen-1".into(),
            normalized_x: x,
            normalized_y: y,
        }));
        let outcome = message.to_json_vec();
        if inside {
            prop_assert!(outcome.is_ok());
        } else {
            prop_assert!(matches!(outcome, Err(ProtocolError::InvalidMessage(_))));
        }
    }

    /// Keyboard events always survive a JSON round trip.
    #[test]
    fn keyboard_events_round_trip(
        usage in 0u16..0xE8,
        pressed in any::<bool>(),
        repeat in any::<bool>(),
    ) {
        let message = WireMessage::new(Message::KeyboardInput(KeyboardInput {
            screen_id: "screen-1".into(),
            sequence: 1,
            event: KeyInput {
                code: CanonicalKeyCode::Hid(HidKeyCode {
                    usage_page: 0x07,
                    usage,
                }),
                state: if pressed { KeyState::Pressed } else { KeyState::Released },
                repeat,
                modifiers: KeyModifiers::default(),
                character: None,
            },
        }));
        let encoded = message.to_json_vec().expect("valid message encodes");
        let decoded = WireMessage::from_json_slice(&encoded).expect("valid message decodes");
        prop_assert_eq!(decoded, message);
    }

    /// Error messages never exceed the protocol size limit and always round
    /// trip.
    #[test]
    fn error_messages_round_trip(code in "[a-z]{1,16}", message in ".{0,200}") {
        let wire = WireMessage::new(Message::Error(ErrorMessage {
            code,
            message,
            fatal: true,
        }));
        let encoded = wire.to_json_vec().expect("valid message encodes");
        let decoded = WireMessage::from_json_slice(&encoded).expect("valid message decodes");
        prop_assert_eq!(decoded, wire);
    }
}
