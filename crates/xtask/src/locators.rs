mod binary;
mod body;
pub mod compare;
mod rank;

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use clap::{Args, Subcommand};
use serde::Serialize;

use crate::XtaskError;
use crate::discord::parse_critical;
use crate::dist;
use crate::sunbird::{io_err, root, with_patched_at};

pub use binary::Binary;
use rank::{Anchors, Ranked, Signals};

const SUGGESTIONS: usize = 3;

#[derive(Debug, Subcommand)]
pub enum LocatorsCmd {
    #[command(
        about = "Suggest where locators that miss a new Discord build went, from a build they matched"
    )]
    Suggest(SuggestArgs),
}

#[derive(Debug, Args)]
pub struct SuggestArgs {
    #[arg(long, help = "A Discord.exe the locators matched on")]
    pub old: PathBuf,
    #[arg(long, help = "The Discord.exe the locators miss on")]
    pub new: PathBuf,
    #[arg(
        long,
        value_delimiter = ',',
        help = "Only these locators, by their check name"
    )]
    pub only: Vec<String>,
    #[arg(long, help = "Report directory, defaults to target/locators")]
    pub out: Option<PathBuf>,
    #[arg(
        long,
        help = "Also rank locators that still match and score the suggestions against what they find"
    )]
    pub eval: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub ok: bool,
    pub name: String,
    pub detail: String,
    pub fields: Vec<(String, u64)>,
}

#[must_use]
pub fn parse_rows(text: &str) -> Vec<Row> {
    text.lines()
        .filter_map(|line| {
            let (ok, rest) = line
                .strip_prefix("ok    ")
                .map(|rest| (true, rest))
                .or_else(|| line.strip_prefix("MISS  ").map(|rest| (false, rest)))?;
            let head = rest.char_indices().nth(20).map_or(rest.len(), |(at, _)| at);
            let tail = &rest[head..];
            let extra = tail.find(' ').unwrap_or(tail.len());
            let name = rest[..head + extra].trim_end().to_owned();
            let detail = tail[extra..].trim().to_owned();
            (!name.is_empty()).then(|| Row {
                ok,
                fields: fields(&detail),
                name,
                detail,
            })
        })
        .collect()
}

fn fields(detail: &str) -> Vec<(String, u64)> {
    let mut found = Vec::new();
    let mut key = String::new();
    for (index, word) in detail
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == ':'))
        .filter(|word| !word.is_empty())
        .enumerate()
    {
        if let Some(field) = word.strip_suffix(':') {
            field.clone_into(&mut key);
            continue;
        }
        let digits = word.trim_start_matches("0x");
        if digits.len() >= 6
            && let Ok(value) = u64::from_str_radix(digits, 16)
            && value >= 0x40_0000
        {
            let field = if key.is_empty() {
                format!("#{index}")
            } else {
                key.clone()
            };
            found.push((field, value));
        }
        key.clear();
    }
    found
}

fn paired(old: &Binary, new: &Binary, row: &Row, other: &Row) -> Vec<(u32, u32)> {
    if !other.ok || !same_shape(row, other) {
        return Vec::new();
    }
    row.fields
        .iter()
        .zip(&other.fields)
        .filter_map(|((_, from), (_, to))| Some((old.func_at(*from)?, new.func_at(*to)?)))
        .collect()
}

fn same_shape(left: &Row, right: &Row) -> bool {
    left.fields
        .iter()
        .map(|(field, _)| field)
        .eq(right.fields.iter().map(|(field, _)| field))
}

struct Module {
    path: String,
    lines: Vec<String>,
}

struct Sources {
    registry: Vec<String>,
    modules: BTreeMap<String, Module>,
    critical: Vec<String>,
}

impl Sources {
    fn read(tree: &Path) -> Result<Self, XtaskError> {
        let text = |relative: &str| {
            let path = tree.join(relative);
            fs::read_to_string(&path).map_err(io_err(path.display().to_string()))
        };
        let registry = vec![
            text("crates/sigscan/src/main.rs")?,
            text("crates/sigs/src/locate.rs")?,
        ];
        let critical = parse_critical(&text("crates/sigs/src/supported.rs")?);
        let dir = tree.join("crates/sigs/src/locate");
        let mut modules = BTreeMap::new();
        for entry in fs::read_dir(&dir).map_err(io_err(dir.display().to_string()))? {
            let path = entry.map_err(io_err(dir.display().to_string()))?.path();
            let (name, file) = if path.is_dir() {
                (path.file_name(), path.join("mod.rs"))
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                (path.file_stem(), path.clone())
            } else {
                continue;
            };
            let (Some(name), Ok(source)) = (
                name.and_then(|name| name.to_str()),
                fs::read_to_string(&file),
            ) else {
                continue;
            };
            let relative = file
                .strip_prefix(tree)
                .unwrap_or(&file)
                .to_string_lossy()
                .replace('\\', "/");
            modules.insert(
                name.to_owned(),
                Module {
                    path: relative,
                    lines: source.lines().map(str::to_owned).collect(),
                },
            );
        }
        Ok(Self {
            registry,
            modules,
            critical,
        })
    }

    fn module_for(&self, name: &str) -> Option<&Module> {
        let quoted = format!("\"{name}\"");
        self.registry.iter().find_map(|source| {
            source.match_indices(&quoted).find_map(|(at, _)| {
                let window = &source[at..source.len().min(at + 1500)];
                self.modules
                    .iter()
                    .filter_map(|(module, found)| {
                        window
                            .match_indices(&format!("{module}::"))
                            .find(|(at, _)| {
                                let before = &window[..*at];
                                before.ends_with("locate::")
                                    || !before.ends_with(|c: char| {
                                        c.is_ascii_alphanumeric() || c == '_' || c == ':'
                                    })
                            })
                            .map(|(at, _)| (at, found))
                    })
                    .min_by_key(|(at, _)| *at)
                    .map(|(_, found)| found)
            })
        })
    }
}

fn sigscan() -> Result<(PathBuf, Sources), XtaskError> {
    let root = std::path::absolute(root()).map_err(io_err("repository root"))?;
    let target = root.join("target/sunbird");
    with_patched_at(&root.join("target/sunbird-tree"), |tree| {
        let sources = Sources::read(tree)?;
        dist::cargo(tree, &target, &["-p", "sigscan"])?;
        Ok((
            target
                .join("release")
                .join(format!("sigscan{}", std::env::consts::EXE_SUFFIX)),
            sources,
        ))
    })
}

fn check(sigscan: &Path, exe: &Path) -> Result<Vec<Row>, XtaskError> {
    let output = Command::new(sigscan)
        .arg(exe)
        .arg("check")
        .output()
        .map_err(io_err(format!("running {}", sigscan.display())))?;
    let rows = parse_rows(&String::from_utf8_lossy(&output.stdout));
    if rows.is_empty() {
        return Err(XtaskError::Discord(format!(
            "sigscan reported no locators for {}\n{}",
            exe.display(),
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    Ok(rows)
}

fn join<T>(handle: std::thread::ScopedJoinHandle<'_, T>) -> T {
    handle
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

fn load(path: &Path) -> Result<Binary, XtaskError> {
    let bytes = fs::read(path).map_err(io_err(path.display().to_string()))?;
    Binary::parse(bytes).map_err(|err| XtaskError::Discord(format!("{}: {err}", path.display())))
}

#[derive(Debug, Serialize)]
pub struct Candidate {
    pub rank: usize,
    pub function: String,
    pub address: String,
    pub score: f64,
    pub pattern: Option<String>,
    pub unique: bool,
    pub signals: Signals,
    pub evidence: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct Field {
    pub field: String,
    pub old: String,
    pub old_function: Option<String>,
    pub confidence: Option<&'static str>,
    pub candidates: Vec<Candidate>,
    pub truth: Option<String>,
    pub hit: Option<usize>,
    pub hunk: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Locator {
    pub name: String,
    pub critical: bool,
    pub new_state: String,
    pub fields: Vec<Field>,
}

#[derive(Debug, Default, Serialize)]
pub struct Score {
    pub fields: usize,
    pub top1: usize,
    pub top3: usize,
}

impl Score {
    fn add(&mut self, fields: &[Field]) {
        for field in fields
            .iter()
            .filter(|field| field.truth.is_some() && !field.candidates.is_empty())
        {
            self.fields += 1;
            self.top1 += usize::from(field.hit == Some(1));
            self.top3 += usize::from(field.hit.is_some());
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub old: String,
    pub new: String,
    pub old_functions: usize,
    pub new_functions: usize,
    pub anchors_from_checks: usize,
    pub anchors_from_strings: usize,
    pub anchors: usize,
    pub still_matching: Vec<String>,
    pub missing_on_old: Vec<String>,
    pub suggestions: Vec<Locator>,
    pub score: Option<Score>,
    pub seconds: f64,
}

fn hex(value: u64) -> String {
    format!("{value:#x}")
}

fn ident(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    out.trim_matches('_').to_owned()
}

fn hunk(module: &Module, locator: &str, field: &str, pattern: &str) -> String {
    let name = ident(&format!("{locator} {}", field.trim_start_matches('#')));
    let lines = &module.lines;
    let at = lines
        .iter()
        .rposition(|line| line == "#[cfg(test)]")
        .unwrap_or(lines.len());
    let before = &lines[at.saturating_sub(3)..at];
    let after = &lines[at..lines.len().min(at + 3)];
    let mut added = Vec::new();
    if before.last().is_some_and(|line| !line.is_empty()) {
        added.push(String::new());
    }
    added.extend([
        format!("pub fn {name}_by_pattern(ix: &crate::index::Index<'_>) -> crate::Found<usize> {{"),
        "   const PATTERN: phoenix_hook::pattern::Pattern =".to_owned(),
        format!("      phoenix_hook::pattern::Pattern::new(\"{pattern}\");"),
        format!("   crate::one(\"{locator} {field} pattern\", &ix.image.scan(PATTERN))"),
        "}".to_owned(),
    ]);
    if !after.is_empty() {
        added.push(String::new());
    }
    let first = at - before.len() + 1;
    let context = before.len() + after.len();
    let mut out = format!(
        "--- a/{path}\n+++ b/{path}\n@@ -{first},{context} +{first},{new} @@\n",
        path = module.path,
        new = context + added.len()
    );
    for line in before {
        let _ = writeln!(out, " {line}");
    }
    for line in added {
        let _ = writeln!(out, "+{line}");
    }
    for line in after {
        let _ = writeln!(out, " {line}");
    }
    out
}

struct Run<'a> {
    old: &'a Binary,
    new: &'a Binary,
    sources: &'a Sources,
    ranked: HashMap<u32, Vec<Ranked>>,
}

struct Job<'a> {
    name: &'a str,
    field: &'a str,
    at: u64,
    truth: Option<u64>,
}

impl<'a> Run<'a> {
    fn new(
        old: &'a Binary,
        new: &'a Binary,
        sources: &'a Sources,
        anchors: &Anchors,
        jobs: &[Job<'_>],
    ) -> Self {
        let mut targets = jobs
            .iter()
            .filter_map(|job| old.func_at(job.at))
            .collect::<Vec<_>>();
        targets.sort_unstable();
        targets.dedup();
        let ranked = binary::parallel(&targets, |&func| {
            rank::rank(old, new, anchors, func, SUGGESTIONS)
        });
        Self {
            old,
            new,
            sources,
            ranked: targets.into_iter().zip(ranked).collect(),
        }
    }

    fn field(&self, job: &Job<'_>) -> Field {
        let mut out = Field {
            field: job.field.to_owned(),
            old: hex(job.at),
            old_function: None,
            confidence: None,
            candidates: Vec::new(),
            truth: job.truth.map(hex),
            hit: None,
            hunk: None,
            note: None,
        };
        let (old, new) = (self.old, self.new);
        let Some((func, ranked)) = old
            .func_at(job.at)
            .and_then(|func| Some((func, self.ranked.get(&func)?)))
        else {
            out.note = Some(if old.is_code(job.at) {
                "code outside every unwind entry, a leaf the index does not cover".to_owned()
            } else {
                "data, not code, nothing to rank".to_owned()
            });
            return out;
        };
        let start = old.funcs[func as usize].start;
        out.old_function = Some(hex(start));
        out.confidence = Some(rank::confidence(ranked));
        let truth_func = job.truth.and_then(|at| new.func_at(at));
        for (index, ranked) in ranked.iter().enumerate() {
            let entry = new.funcs[ranked.func as usize].start;
            let address = if job.at == start {
                Some(entry)
            } else {
                new.site_in(old, job.at, func, ranked.func)
            };
            let mut evidence = ranked.evidence.clone();
            if address.is_none() {
                evidence.push("no instruction like the old site in it".to_owned());
            }
            let pattern = address.and_then(|at| new.unique_pattern(at));
            if truth_func == Some(ranked.func) && out.hit.is_none() {
                out.hit = Some(index + 1);
            }
            out.candidates.push(Candidate {
                rank: index + 1,
                function: hex(entry),
                address: hex(address.unwrap_or(entry)),
                score: (ranked.score * 1000.0).round() / 1000.0,
                unique: pattern.as_ref().is_some_and(|(_, unique)| *unique),
                pattern: pattern.map(|(pattern, _)| pattern),
                signals: ranked.signals.clone(),
                evidence,
            });
        }
        if let (Some(top), Some(module)) =
            (out.candidates.first(), self.sources.module_for(job.name))
            && top.unique
            && let Some(pattern) = &top.pattern
        {
            out.hunk = Some(hunk(module, job.name, job.field, pattern));
        }
        out
    }
}

fn markdown(report: &Report) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "# Locator suggestions\n");
    let _ = writeln!(
        out,
        "- old `{}`, {} functions\n- new `{}`, {} functions\n- anchors {} from passing locators, {} from strings and constants unique on both builds, {} after following calls\n- {} still match, {} miss the old build too\n",
        report.old,
        report.old_functions,
        report.new,
        report.new_functions,
        report.anchors_from_checks,
        report.anchors_from_strings,
        report.anchors,
        report.still_matching.len(),
        report.missing_on_old.len()
    );
    if let Some(score) = &report.score {
        let _ = writeln!(
            out,
            "Evaluation: {} fields, top 1 {} ({:.0}%), top 3 {} ({:.0}%)\n",
            score.fields,
            score.top1,
            percent(score.top1, score.fields),
            score.top3,
            percent(score.top3, score.fields)
        );
    }
    for locator in &report.suggestions {
        let _ = writeln!(
            out,
            "## {}{}\n\nnew build: {}\n",
            locator.name,
            if locator.critical { " (critical)" } else { "" },
            locator.new_state
        );
        for field in &locator.fields {
            let _ = writeln!(
                out,
                "### {} at {} (function {}){}{}\n",
                field.field,
                field.old,
                field.old_function.as_deref().unwrap_or("none"),
                field
                    .confidence
                    .map_or_else(String::new, |confidence| format!(
                        ", confidence {confidence}"
                    )),
                field
                    .truth
                    .as_ref()
                    .map_or_else(String::new, |truth| format!(
                        ", truth {truth}, {}",
                        field
                            .hit
                            .map_or_else(|| "missed".to_owned(), |hit| format!("hit at {hit}"))
                    ))
            );
            if let Some(note) = &field.note {
                let _ = writeln!(out, "{note}\n");
            }
            for candidate in &field.candidates {
                let _ = writeln!(
                    out,
                    "{}. `{}` in `{}`, score {:.3}, pattern {}\n   - {}",
                    candidate.rank,
                    candidate.address,
                    candidate.function,
                    candidate.score,
                    candidate.pattern.as_ref().map_or_else(
                        || "none".to_owned(),
                        |pattern| format!(
                            "`{pattern}` ({})",
                            if candidate.unique {
                                "unique"
                            } else {
                                "not unique"
                            }
                        )
                    ),
                    candidate.evidence.join("\n   - ")
                );
            }
            if let Some(hunk) = &field.hunk {
                let _ = writeln!(out, "\n```diff\n{hunk}```");
            }
            out.push('\n');
        }
    }
    out
}

fn percent(part: usize, whole: usize) -> f64 {
    let part = u32::try_from(part).unwrap_or(u32::MAX);
    let whole = u32::try_from(whole.max(1)).unwrap_or(u32::MAX);
    f64::from(part) * 100.0 / f64::from(whole)
}

type Inputs = (Sources, Vec<Row>, Vec<Row>, Binary, Binary);

fn inputs(args: &SuggestArgs) -> Result<Inputs, XtaskError> {
    let (sigscan, sources) = sigscan()?;
    let (old_rows, new_rows, old, new) = std::thread::scope(|scope| {
        let old_rows = scope.spawn(|| check(&sigscan, &args.old));
        let new_rows = scope.spawn(|| check(&sigscan, &args.new));
        let old = scope.spawn(|| load(&args.old));
        let new = load(&args.new);
        (join(old_rows), join(new_rows), join(old), new)
    });
    let (old_rows, new_rows, old, new) = (old_rows?, new_rows?, old?, new?);
    let unknown = args
        .only
        .iter()
        .filter(|only| old_rows.iter().all(|row| &row.name != *only))
        .cloned()
        .collect::<Vec<_>>();
    if !unknown.is_empty() {
        return Err(XtaskError::Discord(format!(
            "sigscan reports no locator named {}",
            unknown.join(", ")
        )));
    }
    Ok((sources, old_rows, new_rows, old, new))
}

pub fn suggest(args: &SuggestArgs) -> Result<(), XtaskError> {
    let clock = Instant::now();
    let (sources, old_rows, new_rows, old, new) = inputs(args)?;
    let wanted = |name: &str| args.only.is_empty() || args.only.iter().any(|only| only == name);
    let new_by_name = new_rows
        .iter()
        .map(|row| (row.name.as_str(), row))
        .collect::<HashMap<_, _>>();
    let ranked = |row: &Row| {
        row.ok
            && wanted(&row.name)
            && (args.eval || !new_by_name.get(row.name.as_str()).is_some_and(|new| new.ok))
    };
    let checked = old_rows
        .iter()
        .filter(|row| row.ok && !ranked(row))
        .filter_map(|row| Some((row, *new_by_name.get(row.name.as_str())?)))
        .flat_map(|(row, other)| paired(&old, &new, row, other))
        .collect::<Vec<_>>();
    let anchors = Anchors::new(&old, &new, &checked);
    let rows = old_rows
        .iter()
        .filter(|row| ranked(row))
        .collect::<Vec<_>>();
    let jobs = rows
        .iter()
        .flat_map(|row| {
            let truth = new_by_name
                .get(row.name.as_str())
                .filter(|other| args.eval && other.ok && same_shape(row, other));
            row.fields
                .iter()
                .enumerate()
                .map(move |(index, (field, at))| Job {
                    name: &row.name,
                    field,
                    at: *at,
                    truth: truth.map(|other| other.fields[index].1),
                })
        })
        .collect::<Vec<_>>();
    let run = Run::new(&old, &new, &sources, &anchors, &jobs);
    let mut fields = binary::parallel(&jobs, |job| run.field(job)).into_iter();
    let mut score = Score::default();
    let suggestions = rows
        .iter()
        .map(|row| {
            let fields = fields.by_ref().take(row.fields.len()).collect::<Vec<_>>();
            score.add(&fields);
            Locator {
                name: row.name.clone(),
                critical: sources.critical.contains(&row.name),
                new_state: new_by_name.get(row.name.as_str()).map_or_else(
                    || "not reported".to_owned(),
                    |other| format!("{} {}", if other.ok { "ok" } else { "MISS" }, other.detail),
                ),
                fields,
            }
        })
        .collect();
    let report = Report {
        old: args.old.display().to_string(),
        new: args.new.display().to_string(),
        old_functions: old.funcs.len(),
        new_functions: new.funcs.len(),
        anchors_from_checks: anchors.from_checks,
        anchors_from_strings: anchors.from_strings,
        anchors: anchors.len(),
        still_matching: old_rows
            .iter()
            .filter(|row| row.ok && wanted(&row.name) && !ranked(row))
            .map(|row| row.name.clone())
            .collect(),
        missing_on_old: old_rows
            .iter()
            .filter(|row| !row.ok && wanted(&row.name))
            .map(|row| row.name.clone())
            .collect(),
        suggestions,
        score: args.eval.then_some(score),
        seconds: (clock.elapsed().as_secs_f64() * 10.0).round() / 10.0,
    };
    write(
        &args
            .out
            .clone()
            .unwrap_or_else(|| root().join("target/locators")),
        &report,
    )
}

fn write(out: &Path, report: &Report) -> Result<(), XtaskError> {
    fs::create_dir_all(out).map_err(io_err(out.display().to_string()))?;
    let text = markdown(report);
    let json = serde_json::to_string_pretty(report)
        .map_err(|err| XtaskError::Discord(format!("report: {err}")))?;
    for (name, body) in [("suggest.md", &text), ("suggest.json", &json)] {
        let path = out.join(name);
        fs::write(&path, body).map_err(io_err(path.display().to_string()))?;
    }
    println!("{text}");
    println!("wrote {}", out.join("suggest.json").display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: u64 = 0x1_4000_0000;

    fn put(image: &mut [u8], at: usize, bytes: &[u8]) {
        image[at..at + bytes.len()].copy_from_slice(bytes);
    }

    fn rel(from_end: u32, to: u32) -> [u8; 4] {
        to.wrapping_sub(from_end).to_le_bytes()
    }

    fn caller(at: u32, text: u32, callee: u32) -> Vec<u8> {
        let mut code = vec![0x48, 0x8d, 0x15];
        code.extend(rel(at + 7, text));
        code.extend([0x41, 0xb8, 0x09, 0, 0, 0, 0xe8]);
        code.extend(rel(at + 18, callee));
        code.push(0xc3);
        code
    }

    pub(super) fn pe(code: &[(u32, Vec<u8>)], unwound: usize, text: (u32, &[u8])) -> Vec<u8> {
        let mut image = vec![0u8; 0xa00];
        put(&mut image, 0, b"MZ");
        put(&mut image, 0x3c, &0x80u32.to_le_bytes());
        put(&mut image, 0x80, b"PE\0\0");
        put(&mut image, 0x84, &0x8664u16.to_le_bytes());
        put(&mut image, 0x86, &3u16.to_le_bytes());
        put(&mut image, 0x94, &0xf0u16.to_le_bytes());
        put(&mut image, 0x98, &0x20bu16.to_le_bytes());
        put(&mut image, 0x98 + 24, &BASE.to_le_bytes());
        put(&mut image, 0x98 + 56, &0x4000u32.to_le_bytes());
        put(&mut image, 0x98 + 136, &0x3000u32.to_le_bytes());
        let table = u32::try_from(unwound * 12).unwrap();
        put(&mut image, 0x98 + 140, &table.to_le_bytes());
        for (index, (va, raw, flags)) in [
            (0x1000u32, 0x400u32, 0x6000_0020u32),
            (0x2000, 0x600, 0x4000_0040),
            (0x3000, 0x800, 0x4000_0040),
        ]
        .into_iter()
        .enumerate()
        {
            let at = 0x188 + index * 40;
            put(&mut image, at, b".sect\0\0\0");
            put(&mut image, at + 8, &0x200u32.to_le_bytes());
            put(&mut image, at + 12, &va.to_le_bytes());
            put(&mut image, at + 16, &0x200u32.to_le_bytes());
            put(&mut image, at + 20, &raw.to_le_bytes());
            put(&mut image, at + 36, &flags.to_le_bytes());
        }
        put(&mut image, 0x700, &[1, 0, 0, 0]);
        put(&mut image, 0x600 + (text.0 as usize - 0x2000), text.1);
        for (index, (rva, bytes)) in code.iter().enumerate() {
            put(&mut image, 0x400 + (*rva as usize - 0x1000), bytes);
            if index >= unwound {
                continue;
            }
            let end = rva + u32::try_from(bytes.len()).unwrap();
            let at = 0x800 + index * 12;
            put(&mut image, at, &rva.to_le_bytes());
            put(&mut image, at + 4, &end.to_le_bytes());
            put(&mut image, at + 8, &0x2100u32.to_le_bytes());
        }
        image
    }

    fn builds() -> (Binary, Binary) {
        let leaf = vec![0xb8, 0x45, 0x23, 0x01, 0x00, 0xc3];
        let old = pe(
            &[
                (0x1000, caller(0x1000, 0x2020, 0x1020)),
                (0x1020, leaf.clone()),
            ],
            2,
            (0x2020, b"app badge"),
        );
        let new = pe(
            &[
                (0x1000, vec![0x31, 0xc0, 0xc3]),
                (0x1010, caller(0x1010, 0x2040, 0x1040)),
                (0x1040, leaf),
            ],
            2,
            (0x2040, b"app badge"),
        );
        (Binary::parse(old).unwrap(), Binary::parse(new).unwrap())
    }

    #[test]
    fn rows_keep_long_names_and_their_addresses() {
        let rows = parse_rows(
            "noise\nok    spotify idle activity CodePatch { site: 14ccc8544, len: 1 }\nMISS  slider               menu-saturation matched 0 times\nok    gif picker           GifPicker { render: 142f3e55e, search_bar: 142ef2615 }\n",
        );
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].name, "spotify idle activity");
        assert_eq!(rows[0].fields, [("site".to_owned(), 0x1_4ccc_8544)]);
        assert!(!rows[1].ok);
        assert_eq!(rows[1].name, "slider");
        assert_eq!(rows[2].fields[1], ("search_bar".to_owned(), 0x1_42ef_2615));
    }

    #[test]
    fn a_moved_function_is_found_by_its_string_and_pattern() {
        let (old, new) = builds();
        assert_eq!(old.funcs.len(), 2);
        assert_eq!(new.funcs.len(), 3);
        assert_eq!(new.calls.get(1), [2]);
        assert_eq!(
            new.funcs[2],
            binary::Func {
                start: BASE + 0x1040,
                size: 6
            }
        );
        let target = old.func_at(BASE + 0x1005).unwrap();
        let features = old.features(target);
        assert_eq!(features.strings[0].1, "app badge");
        assert_eq!(old.calls.get(target), [1]);
        assert_eq!(features.arity, 0);
        let anchors = Anchors::new(&old, &new, &[]);
        let ranked = rank::rank(&old, &new, &anchors, target, 3);
        assert_eq!(new.funcs[ranked[0].func as usize].start, BASE + 0x1010);
        assert_eq!(
            new.site_in(&old, BASE + 0x100d, target, ranked[0].func),
            Some(BASE + 0x101d)
        );
        let (pattern, unique) = new.unique_pattern(BASE + 0x1010).unwrap();
        assert_eq!(pattern, "48 8D 15 ?? ?? ?? ?? 41 B8 09 00 00 00");
        assert!(unique);
        assert_eq!(new.find(&new.mask_at(BASE + 0x1040, 4)), [BASE + 0x1040]);
    }

    #[test]
    fn hunk_puts_a_pattern_fallback_ahead_of_the_tests() {
        let module = Module {
            path: "crates/sigs/src/locate/badge.rs".to_owned(),
            lines: ["fn x() {", "}", "", "#[cfg(test)]", "mod tests {", "}"]
                .map(str::to_owned)
                .to_vec(),
        };
        let text = hunk(&module, "unread badge", "site", "48 8B ??");
        assert!(text.starts_with(
            "--- a/crates/sigs/src/locate/badge.rs\n+++ b/crates/sigs/src/locate/badge.rs\n@@ -1,6 +1,12 @@\n fn x() {\n }\n \n+pub fn unread_badge_site_by_pattern("
        ));
        assert!(text.contains("Pattern::new(\"48 8B ??\")"));
        assert!(text.ends_with("+}\n+\n #[cfg(test)]\n mod tests {\n }\n"));
    }
}
