use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use plumecord_update::Sha256Hex;
use serde::{Deserialize, Serialize};

use crate::XtaskError;
use crate::cache::exclusive;
use crate::patched::test_in;
use crate::sunbird::{
    am, format_patches, git, io_err, list_patches, number, paths, root, with_patched,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub file: String,
    pub sha: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct State {
    pin: String,
    patches: Vec<Entry>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub writes: Vec<(String, Vec<u8>)>,
    pub removes: Vec<String>,
    pub patches: Vec<Entry>,
}

impl Plan {
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.writes.is_empty() && self.removes.is_empty()
    }

    fn record(&mut self, file: &str, bytes: &[u8]) {
        if let Some(entry) = self.patches.iter_mut().find(|entry| entry.file == file) {
            entry.sha = digest(bytes);
        }
    }
}

pub fn check_name(name: &str) -> Result<(), XtaskError> {
    let valid = (1..=32).contains(&name.len())
        && name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if valid {
        Ok(())
    } else {
        Err(XtaskError::Tree(format!(
            "tree name {name:?} must be 1 to 32 lowercase letters, digits or dashes"
        )))
    }
}

#[must_use]
pub fn digest(bytes: &[u8]) -> String {
    Sha256Hex::of(bytes).to_string()
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn slug(name: &str) -> &str {
    name.trim_start_matches(|c: char| c.is_ascii_digit())
}

pub fn plan(
    snapshot: &[Entry],
    current: &BTreeMap<String, String>,
    exported: &[(String, Vec<u8>)],
) -> Result<Plan, XtaskError> {
    if exported.len() < snapshot.len() {
        return Err(XtaskError::Tree(format!(
            "the tree has {} commits but started from {} patches, remove a patch in patches/sunbird instead",
            exported.len(),
            snapshot.len()
        )));
    }
    let mut next = current
        .keys()
        .map(|file| number(Path::new(file)))
        .filter(|n| *n != u64::MAX)
        .max()
        .unwrap_or(0);
    let mut plan = Plan::default();
    let mut conflicts = Vec::new();
    for (index, (name, bytes)) in exported.iter().enumerate() {
        let sha = digest(bytes);
        let file = match snapshot.get(index) {
            Some(entry) if entry.sha == sha => entry.file.clone(),
            Some(entry) => {
                match current.get(&entry.file) {
                    Some(now) if *now == entry.sha => {}
                    Some(_) => conflicts.push(format!(
                        "{} was changed after this tree was created",
                        entry.file
                    )),
                    None => conflicts.push(format!(
                        "{} was removed or renamed after this tree was created",
                        entry.file
                    )),
                }
                let file = format!("{:04}{}", number(Path::new(&entry.file)), slug(name));
                if file != entry.file {
                    plan.removes.push(entry.file.clone());
                }
                plan.writes.push((file.clone(), bytes.clone()));
                file
            }
            None => {
                next += 1;
                let file = format!("{next:04}{}", slug(name));
                plan.writes.push((file.clone(), bytes.clone()));
                file
            }
        };
        plan.patches.push(Entry { file, sha });
    }
    if conflicts.is_empty() {
        Ok(plan)
    } else {
        Err(XtaskError::TreeConflict(conflicts.join("\n")))
    }
}

fn refreshed(
    series: &[(String, Vec<u8>)],
    canonical: &[(String, Vec<u8>)],
) -> Vec<(String, Vec<u8>)> {
    series
        .iter()
        .zip(canonical)
        .filter(|((_, now), (_, fresh))| now != fresh)
        .map(|((file, _), (_, fresh))| (file.clone(), fresh.clone()))
        .collect()
}

fn dir(name: &str) -> Result<PathBuf, XtaskError> {
    let root = std::path::absolute(root()).map_err(io_err("repository root"))?;
    Ok(root.join("target/trees").join(name))
}

fn checkout(dir: &Path) -> PathBuf {
    let name = dir.file_name().unwrap_or_default().to_string_lossy();
    dir.parent()
        .and_then(Path::parent)
        .unwrap_or(dir)
        .join(format!("tree-{name}"))
}

fn branch(name: &str) -> String {
    format!("plumecord-{name}")
}

pub(crate) fn export_lock() -> Result<fs::File, XtaskError> {
    exclusive(&root().join("target/patches-export"))
}

fn entries(dir: &Path) -> Result<Vec<Entry>, XtaskError> {
    let series = read_series(dir)?;
    Ok(series
        .into_iter()
        .map(|(file, bytes)| Entry {
            sha: digest(&bytes),
            file,
        })
        .collect())
}

fn load(name: &str) -> Result<(PathBuf, State), XtaskError> {
    check_name(name)?;
    let dir = dir(name)?;
    let path = dir.join("tree.json");
    let text = fs::read_to_string(&path).map_err(|_| {
        XtaskError::Tree(format!(
            "no tree {name}, create it with cargo xtask sunbird apply --tree {name}"
        ))
    })?;
    Ok((dir, serde_json::from_str(&text)?))
}

fn save(dir: &Path, state: &State) -> Result<(), XtaskError> {
    let path = dir.join("tree.json");
    fs::write(&path, serde_json::to_string_pretty(state)?)
        .map_err(io_err(path.display().to_string()))
}

pub fn apply(name: &str) -> Result<(), XtaskError> {
    check_name(name)?;
    let dir = dir(name)?;
    let tree = checkout(&dir);
    if tree.exists() {
        return Err(XtaskError::Tree(format!(
            "tree {name} exists at {}, export it or drop it with cargo xtask sunbird drop --tree {name}",
            tree.display()
        )));
    }
    let (submodule, patch_dir, pin) = paths()?;
    let _lock = export_lock()?;
    let patches = list_patches(&patch_dir)?;
    fs::create_dir_all(&dir).map_err(io_err(dir.display().to_string()))?;
    save(
        &dir,
        &State {
            pin: pin.clone(),
            patches: entries(&patch_dir)?,
        },
    )?;
    let path = tree.display().to_string();
    git(
        &submodule,
        &[
            "worktree",
            "add",
            "--lock",
            "-B",
            &branch(name),
            &path,
            &pin,
        ],
    )?;
    am(&tree, &patches, false).map_err(|err| match err {
        XtaskError::Git { output, .. } => XtaskError::Tree(format!(
            "applying the series in tree {name} stopped\n{output}\nresolve it with git -C {path} am --continue"
        )),
        other => other,
    })?;
    println!(
        "tree {name} at {path} on branch {}, {} patches applied. Commit there, then cargo xtask sunbird export --tree {name}",
        branch(name),
        patches.len()
    );
    Ok(())
}

fn exported(dir: &Path, tree: &Path, pin: &str) -> Result<Vec<(String, Vec<u8>)>, XtaskError> {
    let out = dir.join("export");
    if out.exists() {
        fs::remove_dir_all(&out).map_err(io_err(out.display().to_string()))?;
    }
    format_patches(tree, &out, &format!("{pin}..HEAD"))?;
    read_series(&out)
}

fn read_series(dir: &Path) -> Result<Vec<(String, Vec<u8>)>, XtaskError> {
    list_patches(dir)?
        .iter()
        .map(|path| {
            let bytes = fs::read(path).map_err(io_err(path.display().to_string()))?;
            Ok((file_name(path), bytes))
        })
        .collect()
}

fn pending(name: &str, dir: &Path, state: &State) -> Result<Plan, XtaskError> {
    let tree = checkout(dir);
    let changed = git(&tree, &["diff", "--ignore-cr-at-eol", "--stat", "HEAD"])?;
    let untracked = git(&tree, &["ls-files", "--others", "--exclude-standard"])?;
    let dirty = format!("{changed}\n{untracked}").trim().to_owned();
    if !dirty.is_empty() {
        return Err(XtaskError::Tree(format!(
            "tree {name} has uncommitted changes, commit them on branch {} first\n{dirty}",
            branch(name)
        )));
    }
    let (_, patch_dir, _) = paths()?;
    let current = entries(&patch_dir)?
        .into_iter()
        .map(|entry| (entry.file, entry.sha))
        .collect();
    plan(&state.patches, &current, &exported(dir, &tree, &state.pin)?)
}

type Backups = Vec<(PathBuf, Option<Vec<u8>>)>;

fn write_plan(patch_dir: &Path, plan: &Plan) -> Result<Backups, XtaskError> {
    let mut backups = Vec::new();
    for file in plan
        .removes
        .iter()
        .chain(plan.writes.iter().map(|(file, _)| file))
    {
        let path = patch_dir.join(file);
        backups.push((path.clone(), fs::read(&path).ok()));
    }
    let removed = plan.removes.iter().try_for_each(|file| {
        let path = patch_dir.join(file);
        fs::remove_file(&path).map_err(io_err(path.display().to_string()))
    });
    removed
        .and_then(|()| {
            plan.writes.iter().try_for_each(|(file, bytes)| {
                let path = patch_dir.join(file);
                fs::write(&path, bytes).map_err(io_err(path.display().to_string()))
            })
        })
        .inspect_err(|_| restore(&backups))?;
    Ok(backups)
}

fn restore(backups: &Backups) {
    for (path, bytes) in backups.iter().rev() {
        let _ = bytes
            .as_ref()
            .map_or_else(|| fs::remove_file(path), |bytes| fs::write(path, bytes));
    }
}

pub fn export(name: &str) -> Result<(), XtaskError> {
    let (dir, state) = load(name)?;
    let (_, patch_dir, pin) = paths()?;
    let _lock = export_lock()?;
    let mut plan = pending(name, &dir, &state)?;
    if plan.is_empty() {
        println!("tree {name}: nothing to export");
        return Ok(());
    }
    let backups = write_plan(&patch_dir, &plan)?;
    let canonical = match with_patched(&format!("export-{name}"), |tree| exported(&dir, tree, &pin))
    {
        Ok(canonical) => canonical,
        Err(err) => {
            restore(&backups);
            return Err(XtaskError::Tree(format!(
                "patches/sunbird with tree {name}'s patches does not apply, nothing was changed. Patches added since then meet these: create a new tree, cherry-pick branch {}'s commits there, export that\n{err}",
                branch(name)
            )));
        }
    };
    for (file, bytes) in refreshed(&read_series(&patch_dir)?, &canonical) {
        let path = patch_dir.join(&file);
        fs::write(&path, &bytes).map_err(io_err(path.display().to_string()))?;
        println!("refreshed {file}");
        plan.record(&file, &bytes);
    }
    save(
        &dir,
        &State {
            pin: state.pin,
            patches: plan.patches.clone(),
        },
    )?;
    for file in &plan.removes {
        println!("removed {file}");
    }
    for (file, _) in &plan.writes {
        println!("wrote {file}");
    }
    Ok(())
}

pub fn test(name: &str) -> Result<(), XtaskError> {
    let (dir, _) = load(name)?;
    let root = std::path::absolute(root()).map_err(io_err("repository root"))?;
    test_in(&root, &checkout(&dir), &dir.join("target"), true)
}

pub fn remove(name: &str, force: bool) -> Result<(), XtaskError> {
    check_name(name)?;
    let dir = dir(name)?;
    if !dir.exists() {
        return Err(XtaskError::Tree(format!("no tree {name}")));
    }
    let tree = checkout(&dir);
    if !force && tree.exists() {
        let (_, state) = load(name)?;
        let unexported = match pending(name, &dir, &state) {
            Ok(plan) if plan.is_empty() => None,
            Ok(plan) => Some(format!("{} patches to export", plan.writes.len())),
            Err(err) => Some(err.to_string()),
        };
        if let Some(why) = unexported {
            return Err(XtaskError::Tree(format!(
                "tree {name} holds work that is not in patches/sunbird, export it or pass --force\n{why}"
            )));
        }
    }
    let (submodule, _, _) = paths()?;
    let _ = git(
        &submodule,
        &[
            "worktree",
            "remove",
            "--force",
            "--force",
            &tree.display().to_string(),
        ],
    );
    if tree.exists() {
        fs::remove_dir_all(&tree).map_err(io_err(tree.display().to_string()))?;
    }
    fs::remove_dir_all(&dir).map_err(io_err(dir.display().to_string()))?;
    let _ = git(&submodule, &["worktree", "prune"]);
    let _ = git(&submodule, &["branch", "-D", &branch(name)]);
    println!("dropped tree {name} with its checkout and target directory");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(file: &str, text: &str) -> Entry {
        Entry {
            file: file.to_owned(),
            sha: digest(text.as_bytes()),
        }
    }

    fn current(entries: &[Entry]) -> BTreeMap<String, String> {
        entries
            .iter()
            .map(|entry| (entry.file.clone(), entry.sha.clone()))
            .collect()
    }

    fn exported(items: &[(&str, &str)]) -> Vec<(String, Vec<u8>)> {
        items
            .iter()
            .map(|(name, text)| ((*name).to_owned(), text.as_bytes().to_vec()))
            .collect()
    }

    fn base() -> Vec<Entry> {
        vec![
            entry("0001-feat-a.patch", "a"),
            entry("0002-feat-b.patch", "b"),
        ]
    }

    #[test]
    fn tree_names_are_short_lowercase_slugs() {
        check_name("theme-editor").unwrap();
        check_name("t2").unwrap();
        for bad in ["", "-x", "Theme", "a b", "a/b", "..", &"x".repeat(33)] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_write_that_fails_puts_the_old_patches_back() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("0001-old.patch");
        fs::write(&old, "old").unwrap();
        fs::create_dir(dir.path().join("0002-taken.patch")).unwrap();
        let plan = Plan {
            removes: vec!["0001-old.patch".to_owned()],
            writes: vec![
                ("0001-new.patch".to_owned(), b"new".to_vec()),
                ("0002-taken.patch".to_owned(), b"new".to_vec()),
            ],
            ..Plan::default()
        };
        assert!(write_plan(dir.path(), &plan).is_err());
        assert_eq!(fs::read(&old).unwrap(), b"old");
        assert!(!dir.path().join("0001-new.patch").exists());
    }

    #[test]
    fn an_untouched_tree_exports_nothing() {
        let plan = plan(
            &base(),
            &current(&base()),
            &exported(&[("0001-feat-a.patch", "a"), ("0002-feat-b.patch", "b")]),
        )
        .unwrap();
        assert!(plan.is_empty());
        assert_eq!(plan.patches, base());
    }

    #[test]
    fn new_patches_take_numbers_after_every_patch_present_now() {
        let mut now = base();
        now.push(entry("0003-feat-other.patch", "other"));
        now.push(entry("0004-feat-other-two.patch", "other two"));
        let plan = plan(
            &base(),
            &current(&now),
            &exported(&[
                ("0001-feat-a.patch", "a"),
                ("0002-feat-b.patch", "b"),
                ("0003-feat-mine.patch", "mine"),
                ("0004-feat-mine-too.patch", "mine too"),
            ]),
        )
        .unwrap();
        let written: Vec<&str> = plan.writes.iter().map(|(file, _)| file.as_str()).collect();
        assert_eq!(
            written,
            ["0005-feat-mine.patch", "0006-feat-mine-too.patch"]
        );
        assert_eq!(plan.removes, Vec::<String>::new());
        assert_eq!(plan.patches[3].file, "0006-feat-mine-too.patch");
    }

    #[test]
    fn a_fixup_rewrites_its_patch_under_the_same_number() {
        let plan = plan(
            &base(),
            &current(&base()),
            &exported(&[("0001-feat-a.patch", "a"), ("0002-feat-b-v2.patch", "b2")]),
        )
        .unwrap();
        assert_eq!(
            plan.writes,
            [("0002-feat-b-v2.patch".to_owned(), b"b2".to_vec())]
        );
        assert_eq!(plan.removes, ["0002-feat-b.patch"]);
    }

    #[test]
    fn a_fixup_refuses_a_patch_another_task_changed() {
        let mut now = base();
        now[1] = entry("0002-feat-b.patch", "b by someone else");
        let err = plan(
            &base(),
            &current(&now),
            &exported(&[("0001-feat-a.patch", "a"), ("0002-feat-b.patch", "b2")]),
        )
        .unwrap_err();
        assert!(
            matches!(&err, XtaskError::TreeConflict(why) if why.contains("0002-feat-b.patch was changed"))
        );
        let gone = plan(
            &base(),
            &current(&base()[..1]),
            &exported(&[("0001-feat-a.patch", "a"), ("0002-feat-b.patch", "b2")]),
        )
        .unwrap_err();
        assert!(matches!(gone, XtaskError::TreeConflict(why) if why.contains("removed")));
    }

    #[test]
    fn untouched_patches_changed_elsewhere_are_left_alone() {
        let mut now = base();
        now[0] = entry("0001-feat-a.patch", "a by someone else");
        let plan = plan(
            &base(),
            &current(&now),
            &exported(&[
                ("0001-feat-a.patch", "a"),
                ("0002-feat-b.patch", "b"),
                ("0003-feat-c.patch", "c"),
            ]),
        )
        .unwrap();
        assert_eq!(
            plan.writes,
            [("0003-feat-c.patch".to_owned(), b"c".to_vec())]
        );
    }

    #[test]
    fn dropping_a_patch_in_a_tree_is_refused() {
        let err = plan(
            &base(),
            &current(&base()),
            &exported(&[("0001-feat-a.patch", "a")]),
        )
        .unwrap_err();
        assert!(matches!(err, XtaskError::Tree(_)));
    }

    #[test]
    fn export_refreshes_a_later_patch_that_only_applies_with_an_offset() {
        let series = exported(&[
            ("0001-feat-a.patch", "a"),
            ("0002-feat-b.patch", "b at line 393"),
        ]);
        let canonical = exported(&[
            ("0001-feat-a.patch", "a"),
            ("0002-feat-b-renamed.patch", "b at line 287"),
        ]);
        assert_eq!(
            refreshed(&series, &canonical),
            [("0002-feat-b.patch".to_owned(), b"b at line 287".to_vec())]
        );
    }

    #[test]
    fn a_refreshed_patch_does_not_count_as_changed_by_another_task() {
        let base = [entry("0001-feat-a.patch", "a")];
        let mut plan = plan(
            &base,
            &current(&base),
            &exported(&[("0001-feat-a.patch", "a\r")]),
        )
        .unwrap();
        plan.record("0001-feat-a.patch", b"a refreshed");
        assert_eq!(plan.patches, [entry("0001-feat-a.patch", "a refreshed")]);
        super::plan(
            &plan.patches,
            &current(&plan.patches),
            &exported(&[("0001-feat-a.patch", "a changed")]),
        )
        .unwrap();
    }
}
