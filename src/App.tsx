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

  useEffect(() => {
    refresh().catch((err) => setError(String(err)));
    const timer = window.setInterval(() => {
      refresh().catch(() => undefined);
    }, 1000);

    return () => window.clearInterval(timer);
  }, []);

  return (
    <main className="shell">
      <section className="panel" aria-label="SharpVision controls">
        <header className="topbar">
          <div>
            <h1>SharpVision</h1>
            <p>Rust gamma hotkey</p>
          </div>
          <span className={status.rust_running ? "badge online" : "badge"}>
            {status.rust_running ? "Rust Running" : "Rust Not Running"}
          </span>
        </header>

        <button
          className={status.gamma_on ? "power active" : "power"}
          type="button"
          onClick={() => run(() => invoke("toggle_gamma"))}
        >
          <span>{status.gamma_on ? "Gamma ON" : "Gamma OFF"}</span>
        </button>

        <label className="control">
          <span>Strength</span>
          <strong>{status.strength.toFixed(2)}</strong>
          <input
            type="range"
            min="1.5"
            max="2"
            step="0.01"
            value={status.strength}
            onChange={(event) => {
              const value = Number(event.currentTarget.value);
              setStatus((current) => ({ ...current, strength: value }));
              run(() => invoke("set_strength", { value }));
            }}
          />
        </label>

        <label className="control">
          <span>Hotkey</span>
          <input
            className="hotkey"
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

        {error ? <p className="error">{error}</p> : null}
      </section>
    </main>
  );
}

export default App;
