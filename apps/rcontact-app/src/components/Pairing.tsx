import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { backend, errorText } from "../api";
import type { PairingPreview, PairingView, VaultInfo } from "../types";
import { useIsMobileApp } from "../hooks";
import { Field } from "./Field";
import { Modal } from "./Modal";

/** Shown next to every QR code / setup code. */
export const PAIRING_SECURITY_NOTE =
  "Contains your sync server address and access token — never your master password. Only scan with your own device.";

/** Desktop: "Pair iPhone / iPad (QR Code)". */
export function PairDeviceDialog(props: { onClose: () => void; notify: (msg: string) => void }) {
  const [view, setView] = useState<PairingView | null>(null);
  const [err, setErr] = useState("");
  useEffect(() => {
    let alive = true;
    backend
      .pairingInfo()
      .then((v) => alive && setView(v))
      .catch((e) => alive && setErr(errorText(e)));
    return () => {
      alive = false;
    };
  }, []);
  const copy = async () => {
    try {
      await backend.copyPairingCode();
      props.notify("Setup code copied — it is wiped from the clipboard after a minute.");
    } catch (e) {
      setErr(errorText(e));
    }
  };
  return (
    <Modal title="Pair iPhone / iPad (QR Code)" onClose={props.onClose}>
      <p className="hint">
        On the iPhone or iPad: install rContact, tap <strong>Connect to Existing Vault</strong>, then <strong>Scan Setup QR</strong> and
        point the camera here. You only type your master password once, on the iPhone or iPad.
      </p>
      {err && <p className="error">{err}</p>}
      {view && (
        <>
          <div className="qr-box">
            <img src={view.qr} alt="Setup QR code for your iPhone or iPad" width={280} height={280} />
          </div>
          <dl className="pair-summary">
            <dt>Vault</dt>
            <dd>{view.vault_name}</dd>
            <dt>Sync server</dt>
            <dd>{view.server_url}</dd>
            <dt>Access token</dt>
            <dd>••••••••••••</dd>
          </dl>
          <p className="banner warn">🔒 {PAIRING_SECURITY_NOTE} Close this window when you are done.</p>
          <p className="hint">
            No camera? <strong>Copy Setup Code</strong>, send it to yourself (AirDrop / Messages) and use{" "}
            <strong>Paste Setup Code</strong> on the other device.
          </p>
        </>
      )}
      <div className="modal-actions">
        <button onClick={copy} disabled={!view}>
          📋 Copy Setup Code
        </button>
        <button className="primary" onClick={props.onClose}>
          Done
        </button>
      </div>
    </Modal>
  );
}

/** Full-screen camera view: the web view is made see-through (see `html.scanning` in styles.css). */
export function ScanOverlay(props: { onCancel: () => void; title?: string; sub?: string }) {
  useEffect(() => {
    document.documentElement.classList.add("scanning");
    return () => document.documentElement.classList.remove("scanning");
  }, []);
  return createPortal(
    <div className="scan-overlay" role="dialog" aria-label="Scan QR code">
      <div className="scan-top">
        <p>{props.title ?? "Point the camera at the QR code shown on your computer."}</p>
        <p className="scan-sub">{props.sub ?? "Settings → Sync → Pair iPhone / iPad (QR Code)"}</p>
      </div>
      <div className="scan-frame" aria-hidden="true" />
      <div className="scan-bottom">
        <button className="big" onClick={props.onCancel}>
          Cancel
        </button>
      </div>
    </div>,
    document.body,
  );
}

/**
 * "Connect to Existing Vault": scan (iPhone / iPad) or paste a setup code, then either
 * download the vault to this device (`new-device`, asks for the master password)
 * or update the sync settings of the open vault (`existing`).
 */
export function ConnectVaultDialog(props: {
  mode: "new-device" | "existing";
  onClose: () => void;
  onJoined?: (v: VaultInfo) => void;
  onApplied?: () => void;
  onManual?: () => void;
}) {
  const mobileApp = useIsMobileApp();
  const [code, setCode] = useState("");
  const [preview, setPreview] = useState<PairingPreview | null>(null);
  const [name, setName] = useState("");
  const [pw, setPw] = useState("");
  const [busy, setBusy] = useState(false);
  const [scanning, setScanning] = useState(false);
  const cancelled = useRef(false);
  const [err, setErr] = useState("");

  const useCode = async (text: string) => {
    setErr("");
    try {
      const p = await backend.previewPairingCode(text);
      setCode(text);
      setPreview(p);
      setName(p.vault_name);
    } catch (e) {
      setPreview(null);
      setErr(errorText(e));
    }
  };

  const scan = async () => {
    setErr("");
    cancelled.current = false;
    setScanning(true);
    try {
      const text = await backend.scanSetupQr();
      setScanning(false);
      await useCode(text);
    } catch (e) {
      if (!cancelled.current) setErr(errorText(e));
    } finally {
      setScanning(false);
    }
  };
  const cancelScan = () => {
    cancelled.current = true;
    setScanning(false);
    backend.cancelScan().catch(() => {});
  };

  const connect = async () => {
    setBusy(true);
    setErr("");
    try {
      if (props.mode === "existing") {
        await backend.applyPairingCode(code);
        props.onApplied?.();
      } else {
        const v = await backend.joinVaultFromCode(code, pw, name.trim());
        setPw("");
        setCode("");
        props.onJoined?.(v);
      }
    } catch (e) {
      setErr(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const title = props.mode === "existing" ? "Update sync settings from a setup code" : "Connect to an existing vault";
  return (
    <>
      <Modal title={title} onClose={props.onClose}>
        {!preview ? (
          <>
            <p className="hint">
              {props.mode === "new-device"
                ? "On your computer open Settings → Sync → Pair iPhone / iPad (QR Code), then scan it here. The vault is downloaded still-encrypted and opened with your master password."
                : "On the other device open Settings → Sync → Pair iPhone / iPad (QR Code) and scan or paste its setup code."}
            </p>
            {mobileApp && (
              <button className="primary big wide-btn" onClick={scan} disabled={scanning}>
                📷 Scan Setup QR
              </button>
            )}
            <label className="field wide">
              <span className="field-label">{mobileApp ? "Or paste setup code" : "Paste setup code"}</span>
              <textarea
                value={code}
                rows={3}
                placeholder="rcontact://pair?…"
                autoComplete="off"
                autoCapitalize="off"
                autoCorrect="off"
                spellCheck={false}
                onChange={(e) => setCode(e.target.value)}
              />
            </label>
            {err && <p className="error">{err}</p>}
            <div className="modal-actions">
              {props.onManual && (
                <button className="link" onClick={props.onManual}>
                  Enter details manually
                </button>
              )}
              <button onClick={props.onClose}>Cancel</button>
              <button className="primary" disabled={!code.trim()} onClick={() => useCode(code)}>
                Continue
              </button>
            </div>
          </>
        ) : (
          <>
            <dl className="pair-summary">
              <dt>Vault</dt>
              <dd>{preview.vault_name}</dd>
              <dt>Sync server</dt>
              <dd>{preview.server_url}</dd>
              <dt>Access token</dt>
              <dd>received ✓</dd>
            </dl>
            {props.mode === "new-device" ? (
              <form
                onSubmit={(e) => {
                  e.preventDefault();
                  if (pw && !busy) connect();
                }}
              >
                <Field spellCheck autoCorrect="on" label="Name on this device" value={name} onChange={setName} />
                <Field
                  label="Master password"
                  type="password"
                  value={pw}
                  onChange={setPw}
                  autoComplete="current-password"
                />
                <p className="hint">
                  The master password is never in the QR code — type it once here. It decrypts the vault on this device only.
                </p>
                {err && <p className="error">{err}</p>}
                <div className="modal-actions">
                  <button type="button" onClick={() => setPreview(null)}>
                    Back
                  </button>
                  <button className="primary" type="submit" disabled={busy || !pw}>
                    {busy ? "Downloading…" : "Connect & Unlock"}
                  </button>
                </div>
              </form>
            ) : (
              <>
                <p className="hint">This replaces the sync server address and token of the open vault. Only works for the same vault.</p>
                {err && <p className="error">{err}</p>}
                <div className="modal-actions">
                  <button onClick={() => setPreview(null)}>Back</button>
                  <button className="primary" disabled={busy} onClick={connect}>
                    {busy ? "Saving…" : "Use These Sync Settings"}
                  </button>
                </div>
              </>
            )}
          </>
        )}
      </Modal>
      {scanning && <ScanOverlay onCancel={cancelScan} />}
    </>
  );
}
