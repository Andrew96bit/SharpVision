import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import "./App.css";

type AppStatus = {
  gamma_on: boolean;
  rust_running: boolean;
  strength: number;
  hotkey: string;
};

const fallbackStatus: AppStatus = {
  gamma_on: false,
  rust_running: false,
  strength: 1.5,
  hotkey: "F9",
};

function hasTauriBridge() {
  return "__TAURI_INTERNALS__" in window;
}

function keyName(event: React.KeyboardEvent<HTMLInputElement>) {
  const key = event.key.toUpperCase();
  const parts = [];

  if (event.ctrlKey) parts.push("CTRL");
  if (event.altKey) parts.push("ALT");
  if (event.shiftKey && key !== "SHIFT") parts.push("SHIFT");

  if (/^F([1-9]|1[0-9]|2[0-4])$/.test(key) || /^[A-Z0-9]$/.test(key)) {
    parts.push(key);
    return parts.join("+");
  }

  return "";
}

function formatStrength(value: number) {
  return Math.round(value * 100);
}

function App() {
  const [status, setStatus] = useState<AppStatus>(fallbackStatus);
  const [error, setError] = useState("");

  async function refresh() {
    if (!hasTauriBridge()) {
      return;
    }

    setStatus(await invoke<AppStatus>("get_status"));
  }

  async function run<T>(action: () => Promise<T>) {
    try {
      setError("");
      if (hasTauriBridge()) {
        await action();
      }
      await refresh();
    } catch (err) {
      setError(String(err));
    }
  }

  async function minimizeWindow() {
    if (hasTauriBridge()) {
      await invoke("minimize_window");
    }
  }

  async function hideWindow() {
    if (hasTauriBridge()) {
      await invoke("hide_window");
    }
  }

  async function dragWindow(event: React.PointerEvent<HTMLElement>) {
    if (!hasTauriBridge() || event.button !== 0) {
      return;
    }

    const target = event.target as HTMLElement;
    if (target.closest("button, input")) {
      return;
    }

    event.preventDefault();
    await invoke("drag_window");
  }

  useEffect(() => {
    refresh().catch((err) => setError(String(err)));
    const timer = window.setInterval(() => {
      refresh().catch(() => undefined);
    }, 1000);

    return () => window.clearInterval(timer);
  }, []);

  return (
    <main className="shell">
      <section
        className="app-frame"
        aria-label="SharpVision controls"
        onPointerDown={dragWindow}
      >
        <div className="scrim" />
        <header className="hero">
          <div className="brand">
            <div className="logo-mark" aria-hidden="true">
              <span />
              <i />
            </div>
            <div>
              <h1>RGHK</h1>
              <p>Rust Gamma Hotkey</p>
            </div>
          </div>

          <div className="window-actions">
            <button type="button" aria-label="Minimize" onClick={minimizeWindow}>
              <span className="minimize-icon" />
            </button>
            <button type="button" aria-label="Hide to tray" onClick={hideWindow}>
              <span className="close-icon" />
            </button>
          </div>
        </header>

        <div className="separator" />

        <section className="status-card">
          <div className="radiation-icon" aria-hidden="true">
            <span />
          </div>
          <div>
            <h2>Rust Status</h2>
            <p className={status.rust_running ? "good" : "bad"}>
              Rust: {status.rust_running ? "Running" : "Not Running"}
            </p>
          </div>
          <span className={status.rust_running ? "signal good" : "signal bad"} />
        </section>

        <section className="status-card">
          <div className="sun-icon" aria-hidden="true">
            <span />
          </div>
          <div>
            <h2>Gamma Status</h2>
            <p className={status.gamma_on ? "accent" : "muted"}>
              Gamma: {status.gamma_on ? "ON" : "OFF"}
            </p>
          </div>
          <button
            className={status.gamma_on ? "mini-toggle active" : "mini-toggle"}
            type="button"
            onClick={() => run(() => invoke("toggle_gamma"))}
          >
            <span />
            {status.gamma_on ? "ON" : "OFF"}
          </button>
        </section>

        <section className="strength-card">
          <div className="section-head">
            <h2>Strength</h2>
            <strong>{formatStrength(status.strength)}%</strong>
          </div>
          <input
            className="strength-slider"
            type="range"
            min="1.5"
            max="2"
            step="0.01"
            value={status.strength}
            style={
              {
                "--progress": `${((status.strength - 1.5) / 0.5) * 100}%`,
              } as React.CSSProperties
            }
            onChange={(event) => {
              const value = Number(event.currentTarget.value);
              setStatus((current) => ({ ...current, strength: value }));
              run(() => invoke("set_strength", { value }));
            }}
          />
          <div className="range-labels">
            <span>
              Min <b>150%</b>
            </span>
            <span>
              Max <b>200%</b>
            </span>
          </div>
        </section>

        <label className="hotkey-card">
          <span>Hotkey</span>
          <input
            value={status.hotkey}
            onChange={() => undefined}
            onKeyDown={(event) => {
              event.preventDefault();
              const hotkey = keyName(event);
              if (hotkey) {
                setStatus((current) => ({ ...current, hotkey }));
                run(() => invoke("set_hotkey", { hotkey }));
              }
            }}
          />
        </label>

        <footer className="actions">
          <button
            className="primary-action"
            type="button"
            onClick={() => run(() => invoke("toggle_gamma"))}
          >
            <span className="power-icon" aria-hidden="true" />
            Toggle Gamma
          </button>
          <button className="secondary-action" type="button" disabled>
            <span className="gear-icon" aria-hidden="true" />
            Settings
          </button>
          <button className="secondary-action" type="button" onClick={hideWindow}>
            <span className="eye-icon" aria-hidden="true" />
            Hide
          </button>
        </footer>

        <div className="tagline">
          <span />
          <p>
            Made for <b>Rust</b> survivors
          </p>
          <span />
        </div>

        {error ? <p className="error">{error}</p> : null}
      </section>
    </main>
  );
}

export default App;
