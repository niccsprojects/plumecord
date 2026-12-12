use crate::XtaskError;
use std::path::{Path, PathBuf};
use std::process::Command;

const IDENTITY: [&str; 4] = [
    "-c",
    "user.name=Plumecord",
    "-c",
    "user.email=plumecord@users.noreply.github.com",
];
const BRANCH: &str = "plumecord";

pub(crate) fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub(crate) fn io_err(context: impl Into<String>) -> impl FnOnce(std::io::Error) -> XtaskError {
    let context = context.into();
    move |source| XtaskError::Io { context, source }
}

pub fn read_pin(path: &Path) -> Result<String, XtaskError> {
    let raw = std::fs::read_to_string(path).map_err(io_err(path.display().to_string()))?;
    let pin = raw.strip_suffix('\n').unwrap_or(&raw);
    let valid = pin.len() == 40 && pin.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    if valid {
        Ok(pin.to_owned())
    } else {
        Err(XtaskError::InvalidPin(path.display().to_string()))
    }
}

fn number(path: &Path) -> u64 {
    path.file_name()
        .and_then(|name| name.to_str())
        .map(|name| {
            name.chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
        })
        .and_then(|digits| digits.parse().ok())
        .unwrap_or(u64::MAX)
}

pub fn sort_patches(files: &mut [PathBuf]) {
    files.sort_by(|a, b| number(a).cmp(&number(b)).then_with(|| a.cmp(b)));
}

fn list_patches(dir: &Path) -> Result<Vec<PathBuf>, XtaskError> {
    let mut files = Vec::new();
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(files),
        Err(err) => return Err(io_err(dir.display().to_string())(err)),
    };
    for entry in entries {
        let path = entry.map_err(io_err(dir.display().to_string()))?.path();
        if path.extension().is_some_and(|ext| ext == "patch") {
            files.push(std::path::absolute(&path).map_err(io_err(path.display().to_string()))?);
        }
    }
    sort_patches(&mut files);
    Ok(files)
}

fn git(dir: &Path, args: &[&str]) -> Result<String, XtaskError> {
    let output = Command::new("git")
        .args(IDENTITY)
        .args(["-c", "core.autocrlf=false"])
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .map_err(io_err("git"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    } else {
        Err(XtaskError::Git {
            args: args.join(" "),
            output: format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            ),
        })
    }
}

fn am(dir: &Path, patches: &[PathBuf], abort_on_failure: bool) -> Result<(), XtaskError> {
    if patches.is_empty() {
        return Ok(());
    }
    let files: Vec<String> = patches.iter().map(|p| p.display().to_string()).collect();
    let mut args = vec!["am", "--3way"];
    args.extend(files.iter().map(String::as_str));
    git(dir, &args).map(drop).inspect_err(|_| {
        if abort_on_failure {
            let _ = git(dir, &["am", "--abort"]);
        }
    })
}

struct Worktree {
    submodule: PathBuf,
    path: PathBuf,
}

impl Worktree {
    fn remove(&self) {
        let path = self.path.display().to_string();
        let _ = git(&self.submodule, &["worktree", "remove", "--force", &path]);
        let _ = std::fs::remove_dir_all(&self.path);
        let _ = git(&self.submodule, &["worktree", "prune"]);
    }
}

impl Drop for Worktree {
    fn drop(&mut self) {
        self.remove();
    }
}

fn paths() -> Result<(PathBuf, PathBuf, String), XtaskError> {
    let root = root();
    let pin = read_pin(&root.join("vendor/sunbird.pin"))?;
    Ok((
        root.join("vendor/sunbird"),
        root.join("patches/sunbird"),
        pin,
    ))
}

pub fn apply() -> Result<(), XtaskError> {
    let (submodule, patch_dir, pin) = paths()?;
    git(&submodule, &["checkout", "-B", BRANCH, &pin])?;
    am(&submodule, &list_patches(&patch_dir)?, false).map_err(|err| match err {
        XtaskError::Git { output, .. } => XtaskError::AmInProgress(output),
        other => other,
    })
}

pub fn export() -> Result<(), XtaskError> {
    let (submodule, patch_dir, pin) = paths()?;
    let out = std::path::absolute(&patch_dir)
        .map_err(io_err(patch_dir.display().to_string()))?
        .display()
        .to_string();
    git(&submodule, &["rev-parse", "--verify", BRANCH])?;
    for old in list_patches(&patch_dir)? {
        std::fs::remove_file(&old).map_err(io_err(old.display().to_string()))?;
    }
    let range = format!("{pin}..{BRANCH}");
    git(
        &submodule,
        &[
            "format-patch",
            "--zero-commit",
            "--no-signature",
            "--no-numbered",
            "-o",
            &out,
            &range,
        ],
    )
    .map(drop)
}

pub(crate) fn with_patched<T>(
    label: &str,
    run: impl FnOnce(&Path) -> Result<T, XtaskError>,
) -> Result<T, XtaskError> {
    let path =
        std::env::temp_dir().join(format!("plumecord-sunbird-{label}-{}", std::process::id()));
    with_patched_at(path, run)
}

pub(crate) fn with_patched_at<T>(
    path: PathBuf,
    run: impl FnOnce(&Path) -> Result<T, XtaskError>,
) -> Result<T, XtaskError> {
    let (submodule, patch_dir, pin) = paths()?;
    let patches = list_patches(&patch_dir)?;
    let guard = Worktree {
        submodule: submodule.clone(),
        path,
    };
    guard.remove();
    git(
        &submodule,
        &[
            "worktree",
            "add",
            "--detach",
            &guard.path.display().to_string(),
            &pin,
        ],
    )?;
    let result = am(&guard.path, &patches, true).and_then(|()| run(&guard.path));
    drop(guard);
    result
}

pub fn check() -> Result<(), XtaskError> {
    let pin = read_pin(&root().join("vendor/sunbird.pin"))?;
    let head = git(&root(), &["rev-parse", "HEAD:vendor/sunbird"])?;
    if head != pin {
        return Err(XtaskError::PinMismatch { head, pin });
    }
    with_patched("check", |_| Ok(()))
}
