import React, { useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import { Activity, Download } from "lucide-react";
import "./style.css";

type Point = {
  at: number;
  cpu: number | null;
  gpu: number | null;
  temp: number | null;
  gpu_temp: number | null;
  rpm: number | null;
  mhz: number | null;
};
type Field = Exclude<keyof Point, "at">;
const labels: Record<Field, [string, string]> = {
  cpu: ["CPU load", "%"],
  temp: ["CPU peak", "°C"],
  gpu: ["GPU load", "%"],
  gpu_temp: ["GPU peak", "°C"],
  rpm: ["Fastest fan", "rpm"],
  mhz: ["Mean CPU clock", "MHz"],
};
function plot(points: Point[], key: Field, scale: number) {
  const start = points[0]?.at ?? 0,
    span = Math.max(1, (points.at(-1)?.at ?? 0) - start);
  let path = "",
    last = -Infinity;
  for (const p of points) {
    const value = p[key];
    if (value === null) {
      last = -Infinity;
      continue;
    }
    path +=
      (p.at - last > 9 ? "M" : "L") +
      (((p.at - start) * 800) / span).toFixed(2) +
      " " +
      (180 - (170 * value) / scale).toFixed(2) +
      " ";
    last = p.at;
  }
  return path;
}
function summarize(points: Point[]) {
  const valid = points.filter((p) => p.cpu !== null && p.mhz !== null);
  const tail = valid.slice(-40);
  if (tail.length < 40 || tail[39].at - tail[0].at > 220)
    return "Waiting for 40 closely spaced CPU and clock readings.";
  function mean(rows: Point[], field: "cpu" | "mhz") {
    return rows.reduce((s, p) => s + Number(p[field]), 0) / rows.length;
  }
  const a = tail.slice(0, 20),
    b = tail.slice(20);
  if (
    Math.abs(mean(a, "cpu") - mean(b, "cpu")) > 5 ||
    Math.min(mean(a, "cpu"), mean(b, "cpu")) < 30
  )
    return "Comparison paused. Both windows need at least 30% load and similar utilization.";
  const shift = 100 * (mean(b, "mhz") / mean(a, "mhz") - 1);
  return (
    (shift <= -10 ? "Clock drop detected. " : "Clock change ") +
    shift.toFixed(1) +
    "% across two 20-reading windows. Frequency alone cannot prove throttling."
  );
}
function App() {
  const [rows, set] = useState<Point[]>([]),
    [seconds, range] = useState(600),
    [metric, select] = useState<Field>("cpu"),
    [threshold, warn] = useState(85),
    [floor, duty] = useState(25),
    [end, ramp] = useState(80),
    [error, fail] = useState(false);
  useEffect(() => {
    let stop = false,
      timer = 0;
    async function tick() {
      try {
        const r = await fetch("/api/history?seconds=" + seconds, {
          cache: "no-store",
        });
        if (!r.ok) throw Error();
        const samples: Point[] = await r.json();
        if (!stop) {
          set(samples);
          fail(false);
        }
      } catch {
        if (!stop) fail(true);
      }
      if (!stop) timer = window.setTimeout(tick, seconds > 3600 ? 10000 : 3000);
    }
    void tick();
    return () => {
      stop = true;
      clearTimeout(timer);
    };
  }, [seconds]);
  const p = rows.at(-1),
    stale = error || !p || Date.now() / 1000 - p.at > 15;
  const available = rows.flatMap((r) =>
    r[metric] === null ? [] : [r[metric] as number],
  );
  const scale = Math.max(100, ...available);
  const peak = (row: Point) => Math.max(row.temp ?? -100, row.gpu_temp ?? -100);
  const sustained = (sensor: "temp" | "gpu_temp") =>
    rows.length >= 3 &&
    rows.slice(-3).every((r) => (r[sensor] ?? -100) >= threshold) &&
    p!.at - rows.at(-3)!.at <= 15;
  const hot = sustained("temp") || sustained("gpu_temp");
  const curve = (t: number) =>
    floor + (100 - floor) * Math.max(0, Math.min(1, (t - 35) / (end - 35)));
  const stamp = (row?: Point) =>
    row ? new Date(row.at * 1000).toLocaleTimeString() : "—";
  return (
    <main>
      <header>
        <strong>
          <Activity /> Thermal Watch
        </strong>
        <span>
          {stale ? "Waiting for fresh readings" : "Recording · " + stamp(p)}
        </span>
      </header>
      <section>
        <div>
          <small>LOCAL TELEMETRY / LINUX</small>
          <h1>System overview</h1>
        </div>
        <div className="controls">
          <select
            aria-label="History window"
            value={seconds}
            onChange={(e) => range(+e.target.value)}
          >
            <option value={600}>10 minutes</option>
            <option value={3600}>1 hour</option>
            <option value={86400}>24 hours</option>
          </select>
          <a download="telemetry.json" href={"/api/history?seconds=" + seconds}>
            <Download size={16} /> Export
          </a>
        </div>
      </section>
      {error && (
        <p role="alert">History unavailable. Retrying automatically.</p>
      )}
      {p && !stale && <details>
        <summary>Sensor availability · {Object.keys(labels).filter(k=>p[k as Field]!==null).length} / 6 reporting</summary>
        <p>Unavailable readings have no current data. Linux may hide temperature, fan and GPU channels in virtual machines. Run <code>thermal-watch --check-sensors</code> on the host to check support.</p>
        <p>{(Object.keys(labels) as Field[]).filter(k=>p[k]===null).map(k=>labels[k][0]).join(" · ")||"All channels reporting"}</p>
      </details>}
      <div className="metrics">
        {(Object.keys(labels) as Field[]).map((k) => (
          <button key={k} aria-pressed={metric === k} onClick={() => select(k)}>
            {labels[k][0]}
            <b>
              {p?.[k] == null
                ? "Unavailable"
                : p[k]!.toFixed(1) + " " + labels[k][1]}
            </b>
          </button>
        ))}
      </div>
      <article>
        <section>
          <h2>{labels[metric][0]} history</h2>
          <span>{available.length} readings</span>
        </section>
        {available.length >= 2 ? (
          <>
            <small>
              {scale.toFixed(0)} {labels[metric][1]}
            </small>
            <svg viewBox="0 0 800 190" role="img" aria-label="History chart">
              <path d={plot(rows, metric, scale)} />
            </svg>
            <section>
              <span>{stamp(rows[0])}</span>
              <span>{stamp(p)}</span>
            </section>
          </>
        ) : (
          <p>Waiting for two readings. Missing sensors stay blank.</p>
        )}
      </article>
      <div className="split">
        <article>
          <h2>Thermal alerts</h2>
          <label>
            Alert threshold · {threshold} °C
            <input
              type="range"
              min="50"
              max="105"
              value={threshold}
              onChange={(e) => warn(+e.target.value)}
            />
          </label>
          <p role="status">
            {stale
              ? "Data is stale."
              : peak(p!) === -100
                ? "No temperature sensor detected."
                : hot
                  ? "Sustained high temperature"
                  : "No sustained alert"}
          </p>
          <p>
            Three consecutive readings on one device class must reach the threshold. Compare against
            your device specifications.
          </p>
          <h2>Clock stability</h2>
          <p>{summarize(rows)}</p>
        </article>
        <article>
          <h2>Fan curve simulator</h2>
          <p>Simulation only. No hardware settings are written.</p>
          <label>
            Minimum duty · {floor}%
            <input
              type="range"
              min="10"
              max="60"
              value={floor}
              onChange={(e) => duty(+e.target.value)}
            />
          </label>
          <label>
            Full duty at {end} °C
            <input
              type="range"
              min="55"
              max="100"
              value={end}
              onChange={(e) => ramp(+e.target.value)}
            />
          </label>
          <svg
            viewBox="0 0 800 200"
            role="img"
            aria-label="Simulated fan curve"
          >
            <path
              d={Array.from(
                { length: 81 },
                (_, i) =>
                  (i ? "L" : "M") + i * 10 + " " + (190 - curve(i + 20) * 1.8),
              ).join(" ")}
            />
          </svg>
          <section>
            <span>20 °C</span>
            <span>100 °C</span>
          </section>
          <p>
            At 60 °C the simulated fan runs at {Math.round(curve(60))}% duty.
          </p>
        </article>
      </div>
    </main>
  );
}
createRoot(document.getElementById("root")!).render(<App />);
