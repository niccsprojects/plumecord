use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime};

use plumecord_discovery::PhoenixInstall;
use serde::Serialize;
use serde_json::{Value, json};

use crate::sunbird::{io_err, root};
use crate::{BenchArgs, XtaskError};

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Sample {
    pub window_ms: f64,
    pub private_bytes: u64,
    pub working_set: u64,
    pub cpu_percent: f64,
    pub jank_per_1000: Option<f64>,
    pub longest_frame_ms: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Budgets {
    pub cold_start_ms: f64,
    pub idle_memory_bytes: u64,
    pub idle_cpu_percent: f64,
    pub jank_per_1000: f64,
}

pub const BUDGETS: Budgets = Budgets {
    cold_start_ms: 50.0,
    idle_memory_bytes: 25 * 1024 * 1024,
    idle_cpu_percent: 0.5,
    jank_per_1000: 1.0,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Profile {
    #[default]
    Default,
    Wallpaper,
    Layout,
}

impl Profile {
    #[must_use]
    pub const fn budgets(self) -> Budgets {
        match self {
            Self::Wallpaper => Budgets {
                idle_memory_bytes: 41 * 1024 * 1024,
                ..BUDGETS
            },
            Self::Default | Self::Layout => BUDGETS,
        }
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Wallpaper => "wallpaper",
            Self::Layout => "layout",
        }
    }

    #[must_use]
    pub const fn setup(self) -> Option<&'static str> {
        match self {
            Self::Default => None,
            Self::Wallpaper => Some(
                "Before it starts, pick a theme with a 2560 x 1440 or larger wallpaper behind the chat and open a busy channel",
            ),
            Self::Layout => Some(
                "Before it starts, pick Nightfall, whose floating panels exercise the layout rules, and open a busy channel",
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Row {
    pub name: &'static str,
    pub clean: f64,
    pub injected: f64,
    pub added: f64,
    pub budget: f64,
    pub pass: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    pub rows: Vec<Row>,
    pub pass: bool,
}

const SCROLL_SECONDS: u64 = 30;
const WINDOW_TIMEOUT_SECONDS: u32 = 180;
const CLOSE_WAIT_SECONDS: u32 = 30;
const FIRST_PERF_RECORD: &str = "0.1.0-alpha.16";

#[must_use]
pub fn median(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    let mid = values.len() / 2;
    match values.len() {
        0 => f64::NAN,
        len if len % 2 == 1 => values[mid],
        _ => f64::midpoint(values[mid - 1], values[mid]),
    }
}

#[must_use]
pub fn parse_process(json: &str) -> Option<(u64, u64, f64)> {
    let processes = match serde_json::from_str::<Value>(json).ok()? {
        Value::Array(items) => items,
        one => vec![one],
    };
    if processes.is_empty() {
        return None;
    }
    processes
        .iter()
        .try_fold((0, 0, 0.0), |(private, working, cpu), process| {
            Some((
                private + process.get("PrivateMemorySize64")?.as_u64()?,
                working + process.get("WorkingSet64")?.as_u64()?,
                cpu + process.get("CPU")?.as_f64()?,
            ))
        })
}

#[must_use]
pub fn parse_perf_run(json: &str) -> Option<(f64, f64)> {
    let record = serde_json::from_str::<Value>(json).ok()?;
    let jank = record.get("jank")?;
    let total = jank.get("total_frame_count")?.as_f64()?;
    let janky = jank.get("jank_frame_count")?.as_f64()?;
    let longest = jank.get("longest_frame_ms")?.as_f64()?;
    (total > 0.0).then_some((janky / total * 1000.0, longest))
}

#[expect(
    clippy::cast_precision_loss,
    reason = "byte counts stay far below 2^53"
)]
const fn bytes(value: u64) -> f64 {
    value as f64
}

#[must_use]
pub fn report(clean: &[Sample], injected: &[Sample], hook_ms: &[f64], budgets: &Budgets) -> Report {
    let hook = (!hook_ms.is_empty()).then(|| {
        row(
            "hook_ms",
            0.0,
            median(&mut hook_ms.to_vec()),
            budgets.cold_start_ms,
        )
    });
    let rows: Vec<Row> = [
        compare(
            "cold start",
            clean,
            injected,
            |sample| Some(sample.window_ms),
            budgets.cold_start_ms,
        ),
        hook,
        compare(
            "idle memory",
            clean,
            injected,
            |sample| Some(bytes(sample.private_bytes)),
            bytes(budgets.idle_memory_bytes),
        ),
        compare(
            "idle cpu",
            clean,
            injected,
            |sample| Some(sample.cpu_percent),
            budgets.idle_cpu_percent,
        ),
        compare(
            "jank",
            clean,
            injected,
            |sample| sample.jank_per_1000,
            budgets.jank_per_1000,
        ),
    ]
    .into_iter()
    .flatten()
    .collect();
    let pass = rows.iter().all(|row| row.pass);
    Report { rows, pass }
}

fn compare(
    name: &'static str,
    clean: &[Sample],
    injected: &[Sample],
    pick: impl Fn(&Sample) -> Option<f64>,
    budget: f64,
) -> Option<Row> {
    let mut clean: Vec<f64> = clean.iter().filter_map(&pick).collect();
    let mut injected: Vec<f64> = injected.iter().filter_map(&pick).collect();
    if clean.is_empty() || injected.is_empty() {
        return None;
    }
    Some(row(name, median(&mut clean), median(&mut injected), budget))
}

fn row(name: &'static str, clean: f64, injected: f64, budget: f64) -> Row {
    let added = injected - clean;
    Row {
        name,
        clean,
        injected,
        added,
        budget,
        pass: added < budget,
    }
}

pub fn confirm_injected(perf: Option<&str>) -> Result<Value, String> {
    let perf = perf.ok_or_else(|| {
        format!(
            "Plumecord did not record this start, so it may have started Discord without injecting. Check runtime.log and that the installed Plumecord is {FIRST_PERF_RECORD} or newer"
        )
    })?;
    let perf = serde_json::from_str::<Value>(perf)
        .map_err(|err| format!("perf.json from this start is unreadable: {err}"))?;
    if perf.get("started").and_then(Value::as_bool) != Some(true) {
        return Err("Plumecord did not start on this run. Check runtime.log".to_owned());
    }
    if perf.get("safe_mode").and_then(Value::as_bool) != Some(false) {
        return Err(
            "Plumecord ran in safe mode on this start, so it measured nothing. Check runtime.log"
                .to_owned(),
        );
    }
    Ok(perf)
}

#[must_use]
pub fn table(report: &Report) -> String {
    let mut out = format!(
        "{:<12} {:>12} {:>12} {:>12} {:>12}  verdict\n",
        "", "stock", "plumecord", "added", "budget"
    );
    for row in &report.rows {
        let (scale, unit) = match row.name {
            "idle memory" => (1024.0 * 1024.0, " MB"),
            "idle cpu" => (1.0, " %"),
            "jank" => (1.0, " /1000"),
            _ => (1.0, " ms"),
        };
        let show = |value: f64| format!("{:.2}{unit}", value / scale);
        let _ = writeln!(
            out,
            "{:<12} {:>12} {:>12} {:>12} {:>12}  {}",
            row.name,
            show(row.clean),
            show(row.injected),
            show(row.added),
            show(row.budget),
            if row.pass { "pass" } else { "over budget" }
        );
    }
    out
}

struct Target {
    process: String,
    root: PathBuf,
    launcher: PathBuf,
    perf_run: PathBuf,
    perf: PathBuf,
}

struct Measured {
    sample: Sample,
    perf: Value,
}

#[derive(Default)]
struct Runs {
    clean: Vec<Sample>,
    injected: Vec<Sample>,
    hook_ms: Vec<f64>,
    perf: Vec<Value>,
    first_start: Value,
}

pub fn run(args: &BenchArgs) -> Result<(), XtaskError> {
    if !cfg!(windows) {
        return Err(XtaskError::Bench(
            "cargo xtask bench measures Discord on Windows only".to_owned(),
        ));
    }
    let local = std::env::var_os("LOCALAPPDATA")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| XtaskError::Bench("LOCALAPPDATA is unset".to_owned()))?;
    let (install, target) = locate(&local)?;
    if running(&target.process)? {
        return Err(XtaskError::Bench(format!(
            "{} is running, quit it from its tray icon and run the bench again",
            target.process
        )));
    }
    let plumecord = installed_version(&local);
    if !records_perf(&plumecord) {
        return Err(XtaskError::Bench(format!(
            "Plumecord {plumecord} does not record its starts, install {FIRST_PERF_RECORD} or newer"
        )));
    }
    let budgets = args.profile.budgets();
    println!(
        "Benchmarking {:?} {} with Plumecord {plumecord}, {} stock and {} injected starts, profile {}.",
        install.channel,
        install.version,
        args.runs,
        args.runs,
        args.profile.name()
    );
    if let Some(setup) = args.profile.setup() {
        println!("{setup}.");
    }
    println!(
        "Each start waits {} s, samples idle for {} s, then closes the window. Leave Discord alone{}.",
        args.settle,
        args.idle,
        if args.scroll {
            " until it asks you to scroll"
        } else {
            ""
        }
    );
    println!(
        "Turn off Discord's Minimize to Tray first, otherwise each close needs a quit from the tray."
    );
    let Runs {
        clean,
        injected,
        hook_ms,
        perf,
        first_start,
    } = collect(&target, args)?;

    let report = report(&clean, &injected, &hook_ms, &budgets);
    println!("Profile {}", args.profile.name());
    print!("{}", table(&report));
    println!(
        "{}",
        if report.pass {
            "Inside every budget."
        } else {
            "Over budget."
        }
    );
    let out = args
        .out
        .clone()
        .unwrap_or_else(|| root().join("target").join("bench"));
    fs::create_dir_all(&out).map_err(io_err(out.display().to_string()))?;
    let path = out.join("report.json");
    let document = json!({
        "discord": { "channel": format!("{:?}", install.channel), "version": install.version.to_string() },
        "plumecord": plumecord,
        "settle_s": args.settle,
        "idle_s": args.idle,
        "scroll": args.scroll,
        "profile": args.profile,
        "budgets": budgets,
        "cpu_unit": "percent of one core",
        "logical_cores": std::thread::available_parallelism().map_or(1, std::num::NonZero::get),
        "samples": { "stock": clean, "injected": injected },
        "first_start": first_start,
        "hook_ms": hook_ms,
        "perf": perf,
        "rows": report.rows,
        "pass": report.pass,
    });
    fs::write(&path, serde_json::to_vec_pretty(&document)?)
        .map_err(io_err(path.display().to_string()))?;
    println!("Wrote {}", path.display());
    Ok(())
}

fn locate(local: &Path) -> Result<(PhoenixInstall, Target), XtaskError> {
    let install = plumecord_discovery::find_installs(local)
        .into_iter()
        .next()
        .ok_or_else(|| XtaskError::Bench("no Discord Phoenix install found".to_owned()))?;
    let root_dir = install
        .dir
        .parent()
        .ok_or_else(|| XtaskError::Bench(format!("{} has no parent", install.dir.display())))?
        .to_path_buf();
    let data = plumecord_discovery::data_dir(&root_dir);
    let target = Target {
        process: install
            .exe
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("Discord")
            .to_owned(),
        launcher: local.join("Plumecord").join("plumecord.exe"),
        perf_run: data.join("perf-run.json"),
        perf: data.join("plumecord").join("perf.json"),
        root: root_dir,
    };
    if !target.launcher.is_file() {
        return Err(XtaskError::Bench(format!(
            "{} is missing, install Plumecord first",
            target.launcher.display()
        )));
    }
    Ok((install, target))
}

fn collect(target: &Target, args: &BenchArgs) -> Result<Runs, XtaskError> {
    let mut runs = Runs::default();
    for index in 0..args.runs {
        let scroll = args.scroll && index + 1 == args.runs;
        runs.clean
            .push(measure(target, args, false, scroll)?.sample);
        loop {
            let measured = measure(target, args, true, scroll)?;
            let found = measured
                .perf
                .get("locators_found")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            if found > 0 && runs.first_start.is_null() {
                println!("first start after an update, kept apart as first start and run again");
                runs.first_start = json!({ "sample": measured.sample, "perf": measured.perf });
                continue;
            }
            if let Some(hook) = measured.perf.get("hook_ms").and_then(Value::as_f64) {
                runs.hook_ms.push(hook);
            }
            runs.perf.push(measured.perf);
            runs.injected.push(measured.sample);
            break;
        }
    }
    Ok(runs)
}

fn installed_version(local: &Path) -> String {
    fs::read_to_string(local.join("Plumecord").join("state.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|state| state.get("version")?.as_str().map(str::to_owned))
        .unwrap_or_else(|| "unknown".to_owned())
}

fn measure(
    target: &Target,
    args: &BenchArgs,
    inject: bool,
    scroll: bool,
) -> Result<Measured, XtaskError> {
    let label = if inject { "plumecord" } else { "stock" };
    wait_until_closed(&target.process, 0)?;
    let launched = SystemTime::now();
    let window_ms = launch(target, inject)?;
    println!(
        "{label}: window after {window_ms:.0} ms, settling {} s",
        args.settle
    );
    sleep(Duration::from_secs(args.settle));
    let (_, _, cpu_before) = sample(&target.process)?;
    let idle = Instant::now();
    sleep(Duration::from_secs(args.idle));
    let (private_bytes, working_set, cpu_after) = sample(&target.process)?;
    let cpu_percent = (cpu_after - cpu_before) / idle.elapsed().as_secs_f64() * 100.0;
    if scroll {
        println!("Scroll a busy channel for {SCROLL_SECONDS} seconds now");
        sleep(Duration::from_secs(SCROLL_SECONDS));
    }
    close(&target.process)?;
    let jank = scroll
        .then(|| fresh(&target.perf_run, launched))
        .flatten()
        .and_then(|json| parse_perf_run(&json));
    let perf = if inject {
        confirm_injected(fresh(&target.perf, launched).as_deref()).map_err(XtaskError::Bench)?
    } else {
        Value::Null
    };
    Ok(Measured {
        sample: Sample {
            window_ms,
            private_bytes,
            working_set,
            cpu_percent,
            jank_per_1000: jank.map(|(per_1000, _)| per_1000),
            longest_frame_ms: jank.map(|(_, longest)| longest),
        },
        perf,
    })
}

fn fresh(path: &Path, since: SystemTime) -> Option<String> {
    let modified = fs::metadata(path).ok()?.modified().ok()?;
    (modified >= since)
        .then(|| fs::read_to_string(path).ok())
        .flatten()
}

fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

fn shell(script: &str) -> Result<std::process::Output, XtaskError> {
    Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output()
        .map_err(io_err("powershell"))
}

fn failed(output: &std::process::Output) -> XtaskError {
    XtaskError::Bench(format!(
        "powershell failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    ))
}

fn powershell(script: &str) -> Result<String, XtaskError> {
    let output = shell(script)?;
    if !output.status.success() {
        return Err(failed(&output));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn launch(target: &Target, inject: bool) -> Result<f64, XtaskError> {
    let arguments = format!(
        "--discord \"{}\"{}",
        target.root.display(),
        if inject { "" } else { " --no-inject" }
    );
    let script = format!(
        "$name = {name}; $watch = [Diagnostics.Stopwatch]::StartNew(); \
         try {{ Start-Process -FilePath {launcher} -ArgumentList {arguments} -ErrorAction Stop }} \
         catch {{ [Console]::Error.WriteLine($_); exit 1 }}; \
         while ($watch.Elapsed.TotalSeconds -lt {WINDOW_TIMEOUT_SECONDS}) {{ \
         if ([Diagnostics.Process]::GetProcessesByName($name) | Where-Object {{ $_.MainWindowHandle -ne 0 }}) {{ \
         $watch.Elapsed.TotalMilliseconds.ToString([Globalization.CultureInfo]::InvariantCulture); exit 0 }}; \
         Start-Sleep -Milliseconds 10 }}; exit 2",
        name = quoted(&target.process),
        launcher = quoted(&target.launcher.display().to_string()),
        arguments = quoted(&arguments),
    );
    let output = shell(&script)?;
    match output.status.code() {
        Some(0) => {}
        Some(2) => {
            return Err(XtaskError::Bench(format!(
                "Discord's window did not show within {WINDOW_TIMEOUT_SECONDS} s, close Discord and run the bench again"
            )));
        }
        _ => return Err(failed(&output)),
    }
    let shown = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    shown
        .parse()
        .map_err(|_| XtaskError::Bench(format!("unexpected window time {shown:?}")))
}

fn sample(process: &str) -> Result<(u64, u64, f64), XtaskError> {
    let json = powershell(&format!(
        "Get-Process -Name {} | Select-Object PrivateMemorySize64, WorkingSet64, CPU | ConvertTo-Json -Compress",
        quoted(process)
    ))?;
    parse_process(&json).ok_or_else(|| {
        XtaskError::Bench(format!(
            "could not read {process}'s memory and CPU time from {json:?}"
        ))
    })
}

fn running(process: &str) -> Result<bool, XtaskError> {
    let count = powershell(&format!(
        "@([Diagnostics.Process]::GetProcessesByName({})).Count",
        quoted(process)
    ))?;
    Ok(count != "0")
}

fn close(process: &str) -> Result<(), XtaskError> {
    powershell(&format!(
        "[Diagnostics.Process]::GetProcessesByName({}) | Where-Object {{ $_.MainWindowHandle -ne 0 }} | ForEach-Object {{ [void]$_.CloseMainWindow() }}",
        quoted(process)
    ))?;
    wait_until_closed(process, CLOSE_WAIT_SECONDS)
}

fn wait_until_closed(process: &str, patience: u32) -> Result<(), XtaskError> {
    let mut waited = 0;
    while running(process)? {
        if waited == patience {
            println!(
                "{process} is still running, likely in the tray. Quit it from its tray icon to continue."
            );
        }
        waited += 1;
        sleep(Duration::from_secs(1));
    }
    Ok(())
}
