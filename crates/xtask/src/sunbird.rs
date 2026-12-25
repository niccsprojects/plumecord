use crate::XtaskError;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const IDENTITY: [&str; 4] = [
    "-c",
    "user.name=Plumecord",
    "-c",
    "user.email=plumecord@users.noreply.github.com",
];
pub(crate) const BRANCH: &str = "plumecord";
pub(crate) const DENY: &str = "patches/sunbird/deny.toml";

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

pub(crate) fn number(path: &Path) -> u64 {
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

pub(crate) fn list_patches(dir: &Path) -> Result<Vec<PathBuf>, XtaskError> {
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

pub(crate) fn git(dir: &Path, args: &[&str]) -> Result<String, XtaskError> {
    git_reading(dir, args, &[])
}

fn git_reading(dir: &Path, args: &[&str], input: &[u8]) -> Result<String, XtaskError> {
    let mut child = Command::new("git")
        .args(IDENTITY)
        .args(["-c", "core.autocrlf=false", "-c", "commit.gpgsign=false"])
        .arg("-C")
        .arg(dir)
        .args(args)
        .stdin(if input.is_empty() {
            Stdio::null()
        } else {
            Stdio::piped()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(io_err("git"))?;
    let sent = child
        .stdin
        .take()
        .map_or(Ok(()), |mut stdin| stdin.write_all(input));
    let output = child.wait_with_output().map_err(io_err("git"))?;
    if output.status.success() {
        sent.map_err(io_err("git"))?;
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

pub(crate) fn am(
    dir: &Path,
    patches: &[PathBuf],
    abort_on_failure: bool,
) -> Result<(), XtaskError> {
    if patches.is_empty() {
        return Ok(());
    }
    let mut series = Vec::new();
    for path in patches {
        series.extend(std::fs::read(path).map_err(io_err(path.display().to_string()))?);
    }
    git_reading(dir, &["am", "--3way"], &series)
        .map(drop)
        .inspect_err(|_| {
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
        let _ = git(
            &self.submodule,
            &["worktree", "remove", "--force", "--force", &path],
        );
        let _ = std::fs::remove_dir_all(&self.path);
        let _ = git(&self.submodule, &["worktree", "prune"]);
    }
}

impl Drop for Worktree {
    fn drop(&mut self) {
        self.remove();
    }
}

pub(crate) fn paths() -> Result<(PathBuf, PathBuf, String), XtaskError> {
    let root = root();
    let pin = read_pin(&root.join("vendor/sunbird.pin"))?;
    if !root.join("vendor/sunbird/.git").exists() {
        return Err(XtaskError::Build(
            "vendor/sunbird is empty, fill it with `git submodule update --init`".to_owned(),
        ));
    }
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
    let _lock = crate::tree::export_lock()?;
    export_branch(&submodule, &patch_dir, &pin)
}

fn export_branch(submodule: &Path, patch_dir: &Path, pin: &str) -> Result<(), XtaskError> {
    git(submodule, &["rev-parse", "--verify", BRANCH])?;
    let running = git(submodule, &["rev-parse", "--git-path", "rebase-apply"])?;
    if submodule.join(running).exists() {
        return Err(XtaskError::AmInProgress("nothing was exported".to_owned()));
    }
    let fresh = std::env::temp_dir().join(format!("plumecord-export-{}", std::process::id()));
    crate::dist::reset(&fresh)?;
    format_patches(submodule, &fresh, &format!("{pin}..{BRANCH}"))?;
    for old in list_patches(patch_dir)? {
        std::fs::remove_file(&old).map_err(io_err(old.display().to_string()))?;
    }
    for new in list_patches(&fresh)? {
        let to = patch_dir.join(new.file_name().unwrap_or_default());
        std::fs::copy(&new, &to).map_err(io_err(to.display().to_string()))?;
    }
    let _ = std::fs::remove_dir_all(&fresh);
    Ok(())
}

pub(crate) fn format_patches(dir: &Path, out: &Path, range: &str) -> Result<(), XtaskError> {
    git(
        dir,
        &[
            "format-patch",
            "--zero-commit",
            "--no-signature",
            "--no-numbered",
            "--abbrev=8",
            "-o",
            &out.display().to_string(),
            range,
        ],
    )
    .map(drop)
}

pub fn with_patched<T>(
    label: &str,
    run: impl FnOnce(&Path) -> Result<T, XtaskError>,
) -> Result<T, XtaskError> {
    let path =
        std::env::temp_dir().join(format!("plumecord-sunbird-{label}-{}", std::process::id()));
    patched_at(path, run)
}

fn series_key(pin: &str, patches: &[PathBuf]) -> Result<String, XtaskError> {
    let mut all = pin.as_bytes().to_vec();
    for path in patches {
        all.extend(path.file_name().unwrap_or_default().as_encoded_bytes());
        all.extend(std::fs::read(path).map_err(io_err(path.display().to_string()))?);
    }
    Ok(crate::tree::digest(&all))
}

fn owns(path: &Path) -> bool {
    let Ok(admin) = git(path, &["rev-parse", "--absolute-git-dir"]) else {
        return false;
    };
    let back = std::fs::read_to_string(Path::new(&admin).join("gitdir")).unwrap_or_default();
    let real = |path: &Path| std::fs::canonicalize(path).ok();
    real(Path::new(back.trim())).is_some_and(|back| Some(back) == real(&path.join(".git")))
}

fn spare_a_clone(path: &Path) -> Result<(), XtaskError> {
    if path.join(".git").is_dir() {
        return Err(XtaskError::Tree(format!(
            "{} is a clone of its own, not the tree xtask keeps there. Nothing was deleted. Move the clone somewhere else and run this again",
            path.display()
        )));
    }
    Ok(())
}

pub(crate) fn with_patched_at<T>(
    path: &Path,
    run: impl FnOnce(&Path) -> Result<T, XtaskError>,
) -> Result<T, XtaskError> {
    let _lock = crate::cache::exclusive(path)?;
    spare_a_clone(path)?;
    let (submodule, patch_dir, pin) = paths()?;
    let series = series_key(&pin, &list_patches(&patch_dir)?)?;
    let stamp = path.with_extension("series");
    let present = path.join(".git").exists() && owns(path);
    let head = || git(path, &["rev-parse", "HEAD"]).unwrap_or_default();
    if present
        && std::fs::read_to_string(&stamp).is_ok_and(|seen| seen == format!("{series}\n{}", head()))
    {
        git(path, &["reset", "-q", "--hard"])?;
    } else {
        let commit = patched_at(path.with_extension("scratch"), |tree| {
            git(tree, &["rev-parse", "HEAD"])
        })?;
        if present {
            git(path, &["checkout", "-q", "--detach", "-f", &commit])?;
        } else {
            match std::fs::remove_dir_all(path) {
                Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
                    return Err(io_err(path.display().to_string())(err));
                }
                _ => {}
            }
            git(
                &submodule,
                &["worktree", "unlock", &path.display().to_string()],
            )
            .ok();
            git(&submodule, &["worktree", "prune"])?;
            git(
                &submodule,
                &[
                    "worktree",
                    "add",
                    "--lock",
                    "--detach",
                    &path.display().to_string(),
                    &commit,
                ],
            )?;
        }
    }
    git(path, &["clean", "-q", "-f", "-d"])?;
    std::fs::write(&stamp, format!("{series}\n{}", head()))
        .map_err(io_err(stamp.display().to_string()))?;
    run(path)
}

fn patched_at<T>(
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

const SDK_PATHS: [&str; 3] = ["wit/", "crates/sdk/", "crates/sdk-macros/"];
const THEMES_PATHS: [&str; 1] = ["crates/themes/"];
const THEMES_PATCHED_BY: &str = "0004-";

#[must_use]
pub fn touches_sdk(patch: &str) -> Vec<String> {
    touches(patch, &SDK_PATHS)
}

#[must_use]
pub fn touches_themes(name: &str, patch: &str) -> Vec<String> {
    if name.starts_with(THEMES_PATCHED_BY) {
        Vec::new()
    } else {
        touches(patch, &THEMES_PATHS)
    }
}

pub(crate) fn touches(patch: &str, dirs: &[&str]) -> Vec<String> {
    let mut touched: Vec<String> = Vec::new();
    for line in patch.lines() {
        let Some(rest) = line.strip_prefix("diff --git ") else {
            continue;
        };
        let rest = rest.replace('"', "");
        let Some(pair) = rest
            .strip_prefix("a/")
            .and_then(|rest| rest.split_once(" b/"))
        else {
            continue;
        };
        for file in <[&str; 2]>::from(pair) {
            if dirs.iter().any(|dir| file.starts_with(dir))
                && !touched.iter().any(|seen| seen == file)
            {
                touched.push(file.to_owned());
            }
        }
    }
    touched
}

pub(crate) fn themes_crate_is_known(patched: &Path) -> Result<(), XtaskError> {
    let (submodule, _, pin) = paths()?;
    themes_match(&submodule, &pin, patched)
}

fn themes_match(submodule: &Path, pin: &str, patched: &Path) -> Result<(), XtaskError> {
    const THEMES: &str = "crates/themes";
    let tree = |dir: &Path, rev: &str| git(dir, &["rev-parse", &format!("{rev}:{THEMES}")]);
    let changed = git(submodule, &["status", "--porcelain", "--", THEMES])?;
    if !changed.is_empty() {
        return Err(XtaskError::ThemesDrift(changed));
    }
    let have = tree(submodule, "HEAD")?;
    if have == tree(submodule, pin)? || have == tree(patched, "HEAD")? {
        Ok(())
    } else {
        Err(XtaskError::ThemesDrift(format!(
            "{THEMES} is at tree {have}"
        )))
    }
}

pub fn check() -> Result<(), XtaskError> {
    let pin = read_pin(&root().join("vendor/sunbird.pin"))?;
    let head = git(&root(), &["rev-parse", "HEAD:vendor/sunbird"])?;
    if head != pin {
        return Err(XtaskError::PinMismatch { head, pin });
    }
    let mut touched = Vec::new();
    let mut themes = Vec::new();
    for patch in list_patches(&root().join("patches/sunbird"))? {
        let text = std::fs::read_to_string(&patch).map_err(io_err(patch.display().to_string()))?;
        touched.extend(touches_sdk(&text));
        let name = patch.file_name().unwrap_or_default().to_string_lossy();
        themes.extend(touches_themes(&name, &text));
    }
    if !touched.is_empty() {
        return Err(XtaskError::SdkPatched(touched.join(", ")));
    }
    if !themes.is_empty() {
        return Err(XtaskError::ThemesPatched(themes.join(", ")));
    }
    with_patched("check", |_| Ok(()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_export_while_patches_still_apply_keeps_every_patch() {
        let dir = tempfile::tempdir().unwrap();
        let tree = dir.path().join("tree");
        let patches = dir.path().join("patches");
        std::fs::create_dir_all(&tree).unwrap();
        std::fs::create_dir_all(&patches).unwrap();
        let commit = |text: &str| {
            std::fs::write(tree.join("a.txt"), text).unwrap();
            git(&tree, &["add", "a.txt"]).unwrap();
            git(&tree, &["commit", "-q", "-m", text]).unwrap();
            git(&tree, &["rev-parse", "HEAD"]).unwrap()
        };
        git(&tree, &["init", "-q", "-b", BRANCH]).unwrap();
        let pin = commit("base");
        commit("one");
        commit("two");
        export_branch(&tree, &patches, &pin).unwrap();
        let all = list_patches(&patches).unwrap();
        assert_eq!(all.len(), 2);

        git(&tree, &["reset", "-q", "--hard", &pin]).unwrap();
        am(&tree, &all[1..], false).unwrap_err();
        let err = export_branch(&tree, &patches, &pin).unwrap_err();
        assert!(matches!(err, XtaskError::AmInProgress(_)), "{err}");
        assert_eq!(list_patches(&patches).unwrap(), all);
    }

    #[test]
    fn a_clone_in_place_of_the_tree_is_not_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let clone = dir.path().join("sunbird-tree");
        std::fs::create_dir_all(&clone).unwrap();
        git(&clone, &["init", "-q"]).unwrap();
        std::fs::write(clone.join("work.rs"), "mine").unwrap();
        let err = with_patched_at(&clone, |_| Ok(())).unwrap_err().to_string();
        assert!(err.contains("Nothing was deleted"), "{err}");
        assert_eq!(
            std::fs::read_to_string(clone.join("work.rs")).unwrap(),
            "mine"
        );
    }

    #[test]
    fn series_must_not_touch_wit_or_sdk() {
        let sdk = "diff --git a/crates/sdk/src/lib.rs b/crates/sdk/src/lib.rs\n\
                   diff --git a/crates/sdk-macros/src/lib.rs b/crates/sdk-macros/src/lib.rs\n\
                   diff --git a/crates/sdkish/x.rs b/crates/sdkish/x.rs\n";
        assert_eq!(
            touches_sdk(sdk),
            ["crates/sdk/src/lib.rs", "crates/sdk-macros/src/lib.rs"]
        );
        let renamed = "diff --git a/crates/runtime/a.wit b/wit/a.wit\n";
        assert_eq!(touches_sdk(renamed), ["wit/a.wit"]);
        let quoted = "diff --git \"a/wit/\\303\\274.wit\" \"b/wit/\\303\\274.wit\"\n";
        assert_eq!(touches_sdk(quoted), ["wit/\\303\\274.wit"]);
        let half = "diff --git a/crates/runtime/x.rs \"b/crates/sdk/\\303\\274.rs\"\n";
        assert_eq!(touches_sdk(half), ["crates/sdk/\\303\\274.rs"]);
    }

    #[test]
    fn themes_crate_must_be_the_pinned_or_the_patched_one() {
        let repo = tempfile::tempdir().unwrap();
        let dir = repo.path();
        let file = dir.join("crates/themes/src/lib.rs");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let commit = |text: &str| {
            std::fs::write(&file, text).unwrap();
            git(dir, &["add", "-A"]).unwrap();
            git(dir, &["commit", "-q", "-m", "chore(themes): step"]).unwrap();
            git(dir, &["rev-parse", "HEAD"]).unwrap()
        };
        git(dir, &["init", "-q"]).unwrap();
        let pin = commit("pinned");
        themes_match(dir, &pin, dir).unwrap();

        std::fs::write(&file, "edited by hand").unwrap();
        assert!(matches!(
            themes_match(dir, &pin, dir),
            Err(XtaskError::ThemesDrift(_))
        ));
        std::fs::write(dir.join("crates/themes/new.rs"), "").unwrap();
        std::fs::write(&file, "pinned").unwrap();
        assert!(matches!(
            themes_match(dir, &pin, dir),
            Err(XtaskError::ThemesDrift(_))
        ));
        std::fs::remove_file(dir.join("crates/themes/new.rs")).unwrap();

        let patched = tempfile::tempdir().unwrap();
        git(
            dir,
            &[
                "worktree",
                "add",
                "-q",
                "--detach",
                &patched.path().join("tree").display().to_string(),
                &pin,
            ],
        )
        .unwrap();
        commit("patched");
        assert!(matches!(
            themes_match(dir, &pin, &patched.path().join("tree")),
            Err(XtaskError::ThemesDrift(_))
        ));
        themes_match(dir, &pin, dir).unwrap();
    }

    #[test]
    fn later_patches_must_not_touch_the_themes_crate() {
        let themes = "diff --git a/crates/themes/src/css.rs b/crates/themes/src/css.rs\n";
        assert_eq!(
            touches_themes("0067-feat-x.patch", themes),
            ["crates/themes/src/css.rs"]
        );
    }
}
