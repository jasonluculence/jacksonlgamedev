//! Read-only Linux telemetry. Only our private history database is writable.
use axum::{
    extract::{Query, State},
    response::{Html, IntoResponse},
    routing::get,
    Json, Router,
};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    path::Path,
    process::Command,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Debug, Serialize, Clone, PartialEq)]
struct Point {
    at: i64,
    cpu: Option<f64>,
    temp: Option<f64>,
    gpu: Option<f64>,
    gpu_temp: Option<f64>,
    rpm: Option<i64>,
    mhz: Option<f64>,
}

fn counters(stat: &str) -> Option<(u64, u64)> {
    // Exclude guest fields already included in user/nice.
    let fields = stat
        .lines()
        .next()?
        .split_whitespace()
        .skip(1)
        .take(8)
        .map(str::parse::<u64>)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    let idle = fields.get(3)? + fields.get(4).copied().unwrap_or(0);
    Some((fields.iter().sum(), idle))
}

fn usage(prev: (u64, u64), next: (u64, u64)) -> Option<f64> {
    let total = next.0.checked_sub(prev.0)?;
    let busy = total.checked_sub(next.1.checked_sub(prev.1)?)?;
    (total > 0).then(|| 100.0 * busy as f64 / total as f64)
}

fn number(p: &Path) -> Option<i64> {
    fs::read_to_string(p).ok()?.trim().parse().ok()
}

fn scan(root: &Path, point: &mut Point) {
    for dev in fs::read_dir(root).into_iter().flatten().flatten() {
        let name = fs::read_to_string(dev.path().join("name")).unwrap_or_default();
        let gpu = matches!(name.trim(), "amdgpu" | "nouveau" | "i915" | "xe");
        let cpu = matches!(
            name.trim(),
            "coretemp" | "k10temp" | "zenpower" | "cpu_thermal" | "x86_pkg_temp"
        );
        if gpu {
            if let Some(v @ 0..=100) = number(&dev.path().join("device/gpu_busy_percent")) {
                point.gpu = Some(point.gpu.unwrap_or_default().max(v as f64));
            }
        }
        for sensor in fs::read_dir(dev.path()).into_iter().flatten().flatten() {
            let file = sensor.file_name().to_string_lossy().into_owned();
            if !file.ends_with("_input") {
                continue;
            }
            if file.starts_with("fan") {
                if let Some(v @ 0..=100000) = number(&sensor.path()) {
                    point.rpm = Some(point.rpm.unwrap_or(0).max(v));
                }
            } else if file.starts_with("temp") && (gpu || cpu) {
                if let Some(raw @ -40000..=150000) = number(&sensor.path()) {
                    let value = raw as f64 / 1000.;
                    let slot = if gpu {
                        &mut point.gpu_temp
                    } else {
                        &mut point.temp
                    };
                    *slot = Some(slot.unwrap_or(value).max(value));
                }
            }
        }
    }
}

// Linux often exposes a thermal zone even when no corresponding hwmon exists.
// Ignore board and peripheral zones whose labels do not identify the device.
fn thermal_fallback(root: &Path, point: &mut Point) {
    let mut cpu: Option<f64> = None;
    let mut gpu: Option<f64> = None;
    for zone in fs::read_dir(root).into_iter().flatten().flatten() {
        if !zone
            .file_name()
            .to_string_lossy()
            .starts_with("thermal_zone")
        {
            continue;
        }
        let name = fs::read_to_string(zone.path().join("type")).unwrap_or_default();
        let slot = match name.trim().to_lowercase().as_str() {
            "x86_pkg_temp" | "cpu-thermal" | "cpu_thermal" | "cpu-therm" | "cpu0-thermal" => {
                &mut cpu
            }
            "gpu-thermal" | "gpu_thermal" | "gpu-therm" => &mut gpu,
            _ => continue,
        };
        if let Some(v @ -40000..=150000) = number(&zone.path().join("temp")) {
            let value = v as f64 / 1000.;
            *slot = Some(slot.unwrap_or(value).max(value));
        }
    }
    point.temp = point.temp.or(cpu);
    point.gpu_temp = point.gpu_temp.or(gpu);
}

fn sample(previous: &mut Option<(u64, u64)>) -> Point {
    let now = fs::read_to_string("/proc/stat")
        .ok()
        .and_then(|s| counters(&s));
    let cpu = (*previous).zip(now).and_then(|(a, b)| usage(a, b));
    *previous = now;
    let at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let info = fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let clocks: Vec<f64> = info
        .lines()
        .filter_map(|line| line.split_once(':'))
        .filter(|(key, _)| key.trim() == "cpu MHz")
        .filter_map(|(_, v)| v.trim().parse().ok())
        .collect();
    let mhz = (!clocks.is_empty()).then(|| clocks.iter().sum::<f64>() / clocks.len() as f64);
    let mut p = Point {
        at,
        cpu,
        temp: None,
        gpu: None,
        gpu_temp: None,
        rpm: None,
        mhz,
    };
    scan(Path::new("/sys/class/hwmon"), &mut p);
    thermal_fallback(Path::new("/sys/class/thermal"), &mut p);
    if Path::new("/usr/bin/nvidia-smi").exists() {
        if let Ok(out) = Command::new("/usr/bin/timeout")
            .args([
                "2",
                "/usr/bin/nvidia-smi",
                "--query-gpu=temperature.gpu,utilization.gpu",
                "--format=csv,noheader,nounits",
            ])
            .output()
        {
            for line in String::from_utf8_lossy(&out.stdout).lines() {
                if let Some((t, u)) = line.split_once(',') {
                    if let Ok(v @ 0..=150) = t.trim().parse::<i32>() {
                        p.gpu_temp = Some(p.gpu_temp.unwrap_or_default().max(v as f64));
                    }
                    if let Ok(v @ 0..=100) = u.trim().parse::<i32>() {
                        p.gpu = Some(p.gpu.unwrap_or_default().max(v as f64));
                    }
                }
            }
        }
    }
    p
}

fn save(db: &mut Connection, p: &Point) -> rusqlite::Result<()> {
    let tx = db.transaction()?;
    tx.execute(
        "INSERT OR REPLACE INTO samples VALUES(?,?,?,?,?,?,?)",
        params![p.at, p.cpu, p.temp, p.gpu, p.gpu_temp, p.rpm, p.mhz],
    )?;
    tx.execute("DELETE FROM samples WHERE at < ?", [p.at - 86400])?;
    tx.commit()
}

fn load(db: &Connection, seconds: i64) -> rusqlite::Result<Vec<Point>> {
    let mut q = db.prepare("SELECT * FROM samples WHERE at >= unixepoch()-? ORDER BY at")?;
    let rows = q.query_map([seconds], |r| {
        Ok(Point {
            at: r.get(0)?,
            cpu: r.get(1)?,
            temp: r.get(2)?,
            gpu: r.get(3)?,
            gpu_temp: r.get(4)?,
            rpm: r.get(5)?,
            mhz: r.get(6)?,
        })
    })?;
    rows.collect()
}

#[derive(Deserialize)]
struct Range {
    seconds: Option<i64>,
}

async fn history(
    State(path): State<String>,
    Query(range): Query<Range>,
) -> Result<Json<Vec<Point>>, axum::http::StatusCode> {
    let failed = axum::http::StatusCode::INTERNAL_SERVER_ERROR;
    tokio::task::spawn_blocking(move || {
        load(
            &Connection::open(path)?,
            range.seconds.unwrap_or(600).clamp(60, 86400),
        )
    })
    .await
    .map_err(|_| failed)?
    .map(Json)
    .map_err(|_| failed)
}

fn init(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS samples(at INTEGER PRIMARY KEY,cpu REAL,temp REAL,gpu REAL,gpu_temp REAL,rpm INTEGER,mhz REAL)")
}

#[tokio::main]
async fn main() {
    if env::args().any(|a| a == "--check-sensors") {
        let mut previous = None;
        let _ = sample(&mut previous);
        std::thread::sleep(Duration::from_secs(1));
        let p = sample(&mut previous);
        for (sensor, value) in [
            ("CPU load %", p.cpu),
            ("CPU MHz", p.mhz),
            ("CPU °C", p.temp),
            ("GPU load %", p.gpu),
            ("GPU °C", p.gpu_temp),
            ("fan RPM", p.rpm.map(|n| n as f64)),
        ] {
            println!(
                "{sensor}   {}",
                value
                    .map(|x| format!("{x:.2}"))
                    .unwrap_or_else(|| "unavailable".into())
            );
        }
        return;
    }
    let path = env::var("THERMAL_DB").unwrap_or_else(|_| "thermal.db".into());
    let mut db = Connection::open(&path).expect("Open history");
    init(&db).expect("Initialize history");
    let router = Router::new()
        .route("/", get(|| async { Html(include_str!("../index.html")) }))
        .route(
            "/dist/app.js",
            get(|| async {
                (
                    [("content-type", "text/javascript")],
                    include_str!("../dist/app.js"),
                )
                    .into_response()
            }),
        )
        .route(
            "/dist/app.css",
            get(|| async {
                (
                    [("content-type", "text/css")],
                    include_str!("../dist/app.css"),
                )
                    .into_response()
            }),
        )
        .route("/api/history", get(history))
        .with_state(path);
    let socket = tokio::net::TcpListener::bind("127.0.0.1:8755")
        .await
        .expect("Bind localhost");
    std::thread::spawn(move || {
        let mut previous = None;
        loop {
            if let Err(e) = save(&mut db, &sample(&mut previous)) {
                eprintln!("History error {e}");
            }
            std::thread::sleep(Duration::from_secs(3));
        }
    });
    axum::serve(socket, router).await.unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn counter_resets_and_guest_time() {
        assert_eq!(counters("cpu 10 20 30 40 5 0 0 0 10 20"), Some((105, 45)));
        assert_eq!(usage((10, 5), (30, 10)), Some(75.0));
        assert_eq!(usage((10, 5), (10, 5)), None);
        assert_eq!(usage((10, 5), (1, 1)), None);
    }
    #[test]
    fn sensor_units_and_missing_data() {
        let root = env::temp_dir().join(format!("thermal-tests-{}", std::process::id()));
        let chip = root.join("hwmon0");
        fs::create_dir_all(&chip).unwrap();
        fs::write(chip.join("name"), "coretemp").unwrap();
        fs::write(chip.join("temp1_input"), "56500").unwrap();
        fs::write(chip.join("temp2_input"), "999000").unwrap();
        let mut p = Point {
            at: 0,
            cpu: None,
            temp: None,
            gpu: None,
            gpu_temp: None,
            rpm: None,
            mhz: None,
        };
        scan(&root, &mut p);
        assert_eq!(p.temp, Some(56.5));
        assert_eq!(p.gpu, None);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn thermal_zones_are_typed_and_never_replace_hwmon() {
        let root = env::temp_dir().join(format!("zone-tests-{}", std::process::id()));
        let mut point = Point {
            at: 0,
            cpu: None,
            temp: None,
            gpu: None,
            gpu_temp: None,
            rpm: None,
            mhz: None,
        };
        for (i, (kind, reading)) in [
            ("acpitz", "89000"),
            ("cpu-thermal", "51000"),
            ("gpu-thermal", "67000"),
            ("gpu-thermal", "invalid"),
            ("gpu-thermal", "900000"),
        ]
        .iter()
        .enumerate()
        {
            let zone = root.join(format!("thermal_zone{i}"));
            fs::create_dir_all(&zone).unwrap();
            fs::write(zone.join("type"), kind).unwrap();
            fs::write(zone.join("temp"), reading).unwrap();
        }
        thermal_fallback(&root, &mut point);
        assert_eq!(point.temp, Some(51.0));
        assert_eq!(point.gpu_temp, Some(67.0));
        point.temp = Some(47.0);
        thermal_fallback(&root, &mut point);
        assert_eq!(point.temp, Some(47.0));
        let device = root.join("hwmon0");
        fs::create_dir_all(device.join("device")).unwrap();
        fs::write(device.join("name"), "amdgpu").unwrap();
        fs::write(device.join("device/gpu_busy_percent"), "75").unwrap();
        fs::write(device.join("fan1_input"), "0").unwrap();
        fs::write(device.join("temp1_input"), "68300").unwrap();
        scan(&root, &mut point);
        assert_eq!(point.gpu, Some(75.));
        assert_eq!(point.rpm, Some(0));
        assert_eq!(point.gpu_temp, Some(68.3));
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn retention_and_nulls() {
        let mut db = Connection::open_in_memory().unwrap();
        init(&db).unwrap();
        let mut p = sample(&mut None);
        let now = p.at;
        p.at -= 86401;
        save(&mut db, &p).unwrap();
        p.at = now;
        save(&mut db, &p).unwrap();
        assert_eq!(load(&db, 600).unwrap(), vec![p]);
        assert_eq!(
            db.query_row("SELECT count(*) FROM samples", [], |r| r.get::<_, i32>(0))
                .unwrap(),
            1
        );
    }
}
