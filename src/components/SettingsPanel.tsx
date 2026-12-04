import { Keyboard, RotateCcw, Save } from "lucide-react";
import { useEffect, useState } from "react";
import type { SharingSettings } from "../types";
import { Toggle } from "./Toggle";

interface SettingsPanelProps {
  settings: SharingSettings;
  onSave: (settings: SharingSettings) => Promise<void>;
}

const DEFAULT_SETTINGS: SharingSettings = {
  takeControlOnLocalInput: true,
  launchAtLogin: false,
  syncClipboard: true,
  keyInputMode: "raw",
};

export function SettingsPanel({ settings, onSave }: SettingsPanelProps) {
  const [draft, setDraft] = useState(settings);
  const [saving, setSaving] = useState(false);

  useEffect(() => setDraft(settings), [settings]);

  const dirty = JSON.stringify(draft) !== JSON.stringify(settings);

  const save = async () => {
    setSaving(true);
    try {
      await onSave(draft);
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="settings-layout">
      <section className="settings-card panel-card">
        <div className="panel-card__heading">
          <div>
            <span className="eyebrow">行为</span>
            <h2>控制与启动</h2>
          </div>
          <Keyboard size={20} />
        </div>

        <div className="toggle-setting">
          <div>
            <strong>共享剪贴板文本</strong>
            <p>在任意一台电脑上复制的文字，会出现在另一台电脑的剪贴板里。</p>
          </div>
          <Toggle
            checked={draft.syncClipboard}
            label="共享剪贴板文本"
            onChange={(checked) =>
              setDraft((current) => ({ ...current, syncClipboard: checked }))
            }
          />
        </div>
        <div className="toggle-setting">
          <div>
            <strong>本机鼠标优先</strong>
            <p>检测到目标电脑本地鼠标操作时，立即交还控制；键盘始终跟随当前指针所在屏幕。</p>
          </div>
          <Toggle
            checked={draft.takeControlOnLocalInput}
            label="本机鼠标优先"
            onChange={(checked) =>
              setDraft((current) => ({ ...current, takeControlOnLocalInput: checked }))
            }
          />
        </div>
        <div className="toggle-setting">
          <div>
            <strong>由对方电脑的输入法组字</strong>
            <p>
              打开后按键原样送到对方电脑，由对方电脑的输入法自己组字，这样才
              能切换和使用对方电脑上的输入法。关闭时本机输入法组好的文字会直接
              送过去，对面的输入法看不到按键，因此在对面上无法输入中文。
            </p>
          </div>
          <Toggle
            checked={draft.keyInputMode === "raw"}
            label="由对方电脑的输入法组字"
            onChange={(checked) =>
              setDraft((current) => ({
                ...current,
                keyInputMode: checked ? "raw" : "text",
              }))
            }
          />
        </div>
        <div className="toggle-setting">
          <div>
            <strong>登录后自动启动</strong>
            <p>签名安装包完成后启用；当前开发版暂不写入系统启动项。</p>
          </div>
          <Toggle
            checked={draft.launchAtLogin}
            label="登录后自动启动"
            disabled
            onChange={() => undefined}
          />
        </div>
      </section>

      <div className="settings-actions">
        <button
          type="button"
          className="button button--quiet"
          onClick={() => setDraft(DEFAULT_SETTINGS)}
        >
          <RotateCcw size={15} /> 恢复默认
        </button>
        <span>{dirty ? "有尚未保存的更改" : "设置已同步"}</span>
        <button
          type="button"
          className="button button--primary"
          disabled={!dirty || saving}
          onClick={save}
        >
          <Save size={15} /> {saving ? "正在保存…" : "保存设置"}
        </button>
      </div>
    </div>
  );
}
