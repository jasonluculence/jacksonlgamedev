# Thermal Watch

Inspect CPU and GPU activity, see sustained temperature warnings and test a proposed fan curve without changing the machine. This local Linux dashboard uses Rust, SQLite and React. No administrator access or third-party telemetry service is required.

![Live Linux CPU history and simulated fan curve](preview.png)

## Start on Linux

Use stable Rust, a C compiler and Node 24. Build the frontend first. Rust embeds the resulting files.

~~~sh
npm ci
npm run build
cargo run --release
~~~

Open [the dashboard](http://127.0.0.1:8755). Stop with Ctrl+C. The collector starts immediately, sampling roughly every three seconds. Load needs two samples. Use THERMAL_DB to relocate the history database. Rows older than 24 hours are removed on the next write. Export the current interval as JSON before it expires.

## Check this machine

After building, run `./target/release/thermal-watch --check-sensors`. This read-only probe prints the current six channels before opening any database or listening socket. The dashboard also lists missing channels under **Sensor availability**. Where hwmon has no CPU or GPU temperature, the collector reads recognized CPU and GPU zones in /sys/class/thermal. It ignores unspecified board temperatures. A stopped fan can legitimately report zero RPM.

In the hosted Linux check, two busy processes raised the median reported load from 0.33% to 50.46% on four logical CPUs. Each comparison window had six samples. The VM exposed frequency and utilization only. Temperature, fan and GPU parsing were tested with synthetic sensor files. Physical accuracy remains unverified. Run `python3 check_load.py` after a debug build on an idle Linux host to repeat this bounded load test. It uses the default app port, so stop the dashboard first.

[Raw measurements](results/reliability.json) · [measurement job](https://github.com/jasonluculence/jacksonlgamedev/actions/runs/50982910169) · [source](https://github.com/jasonluculence/jacksonlgamedev/tree/7f60809abfe08c4cec2fbb061414ce34fa1631b2)

## What each reading means

- CPU utilization comes from differences in /proc/stat with idle and I/O wait excluded from busy time. Counter resets produce a gap. The clock is a mean of logical CPU MHz values exposed by /proc/cpuinfo.
- The hwmon reader takes the hottest channel across recognized CPU and GPU devices and the highest reported fan speed. GPU utilization can come from gpu_busy_percent or NVIDIA's nvidia-smi at /usr/bin. Values are independent maxima, so on multi-GPU systems they can come from different cards.
- Missing sensors remain unavailable. VMs and WSL frequently expose only CPU data. A driver that hides readings cannot be monitored by this app.
- Three closely spaced hot readings on the same device class trigger an alert. Alternating CPU and GPU spikes cannot trigger it together. A clock decline of at least 10% flags a possible regression when 20-reading windows have comparable load. Check workload and power policy before inferring thermal throttling.
- Fan duty ramps linearly from the selected minimum at 35 °C to 100% at the selected endpoint. Sliders are browser-only. This app cannot control cooling or replace firmware protection.

The unauthenticated service listens only on IPv4 loopback. Other users on the machine may access readings. Native Windows and macOS sensor drivers are outside this release.

## Verification

Run npm run build, cargo test, cargo build, npx playwright install chromium and npm test. The browser suite verifies actual Linux CPU data and a separate synthetic high-temperature case. CI saves a browser screenshot as an artifact.
