use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use semver::Version;

use crate::XtaskError;
use crate::sunbird::{git, io_err, read_pin};

pub const SOURCE: &str = "SOURCE.txt";
const ENGINE: &str = "vendor/sunbird";
const PATCHED: &str = "target/sunbird-tree";
const ANDROID: &str = "web/plugins/frida-gadget-*";
pub const REPOSITORY: &str = "https://github.com/niccsprojects/plumecord";
pub const PORTED: [&str; 27] = [
    "block-keywords",
    "call-timer",
    "dearrow",
    "favorite-anything",
    "game-activity-toggle",
    "ignore-calls",
    "member-count",
    "message-latency",
    "new-guild-settings",
    "no-blocked-messages",
    "reverse-image-search",
    "role-color-everywhere",
    "send-timestamps",
    "server-list-indicators",
    "session-notifier",
    "show-me-your-name",
    "show-timeout-duration",
    "silent-message-toggle",
    "silent-typing",
    "taptap",
    "text-replace",
    "translate",
    "typing-indicator",
    "unsuppress-embeds",
    "view-icons",
    "view-raw",
    "voice-indicator",
];

#[must_use]
pub fn archive_name(version: &Version) -> String {
    format!("source-{version}.zip")
}

#[must_use]
pub fn source_text(
    version: &Version,
    commit: &str,
    pin: &str,
    modules: &BTreeSet<String>,
    plugins: &BTreeSet<String>,
) -> String {
    let (ported, plugins): (Vec<&String>, Vec<&String>) = plugins
        .iter()
        .partition(|name| PORTED.contains(&name.as_str()));
    let list = |names: Vec<&String>| {
        names.into_iter().fold(String::new(), |mut out, name| {
            let _ = writeln!(out, "  plugins/{name}.wasm");
            out
        })
    };
    format!(
        "Plumecord {version}, built from commit {commit}\n\
         Sunbird commit {pin} with the changes in patches/sunbird\n\
         \n\
         Under the GPL 3.0, see LICENSE.txt, with parts under the EUPL 1.2, see LICENSE-Sunbird.txt\n\
         \n\
         The Sunbird engine with Plumecord's changes and Plumecord's own crates\n\
         \x20 plumecord.exe\n\
         \x20 plumecord.dll\n\
         \n\
         Plugins that also hold code, texts or pictures of GPL plugins, CREDITS.md names them\n\
         {}\
         \n\
         Under the EUPL 1.2, see LICENSE-Sunbird.txt\n\
         \n\
         The other plugins of the engine\n\
         {}\
         \n\
         Under the GPL 3.0 or later, see LICENSE.txt\n\
         \n\
         Plumecord's own plugins\n\
         \x20 modules.json\n\
         \x20 news.json, only in versions with notes\n\
         {}\
         \n\
         Under their own licences, see THIRD-PARTY.txt\n\
         \n\
         The other components inside these files\n\
         \n\
         The complete source is in {}, next to the setup on\n\
         {REPOSITORY}/releases/tag/v{version}\n",
        list(ported),
        list(plugins),
        list(modules.iter().collect()),
        archive_name(version),
    )
    .replace('\n', "\r\n")
}

struct Store {
    root: PathBuf,
    dir: PathBuf,
    alternates: std::ffi::OsString,
}

impl Store {
    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new("git");
        command
            .current_dir(&self.root)
            .env("GIT_OBJECT_DIRECTORY", self.dir.join("objects"))
            .env("GIT_ALTERNATE_OBJECT_DIRECTORIES", &self.alternates)
            .env("GIT_INDEX_FILE", self.dir.join("index"))
            .args(["-c", "core.autocrlf=false", "-c", "core.eol=lf"])
            .args(args);
        command
    }

    fn run(&self, args: &[&str]) -> Result<String, XtaskError> {
        let output = self.command(args).output().map_err(io_err("git"))?;
        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
        } else {
            Err(XtaskError::Git {
                args: args.join(" "),
                output: String::from_utf8_lossy(&output.stderr).into_owned(),
            })
        }
    }

    fn refuse_private(&self, tree: &str, private: &[String]) -> Result<(), XtaskError> {
        let mut args = vec!["grep", "-l", "-i", "-F"];
        for text in private {
            args.extend(["-e", text]);
        }
        args.push(tree);
        let output = self.command(&args).output().map_err(io_err("git grep"))?;
        match output.status.code() {
            Some(1) => Ok(()),
            Some(0) => Err(XtaskError::Build(format!(
                "the source archive would hold a path or an address of this computer in\n{}",
                String::from_utf8_lossy(&output.stdout)
            ))),
            _ => Err(XtaskError::Git {
                args: "grep".to_owned(),
                output: String::from_utf8_lossy(&output.stderr).into_owned(),
            }),
        }
    }
}

fn private(root: &Path) -> Vec<String> {
    let home = std::env::home_dir().map_or_default(|home| home.display().to_string());
    let mail = git(root, &["config", "user.email"]).unwrap_or_default();
    let mut found = vec![
        home.replace('\\', "/"),
        home.replace('\\', "\\\\"),
        home,
        mail,
    ];
    found.retain(|text| !text.is_empty() && !text.ends_with("@users.noreply.github.com"));
    found
}

pub fn write_archive(
    root: &Path,
    tree: &Path,
    commit: &str,
    version: &Version,
    out: &Path,
) -> Result<PathBuf, XtaskError> {
    let engine = root.join(ENGINE);
    let pin = read_pin(&root.join("vendor/sunbird.pin"))?;
    let patched = git(tree, &["rev-parse", "HEAD"])?;
    let objects = |dir: &Path| {
        git(
            dir,
            &[
                "rev-parse",
                "--path-format=absolute",
                "--git-path",
                "objects",
            ],
        )
        .map(PathBuf::from)
    };
    let dir = std::env::temp_dir().join(format!("plumecord-source-{}", std::process::id()));
    fs::create_dir_all(dir.join("objects")).map_err(io_err(dir.display().to_string()))?;
    let store = Store {
        root: root.to_path_buf(),
        alternates: std::env::join_paths([objects(root)?, objects(&engine)?])
            .map_err(|err| XtaskError::Build(err.to_string()))?,
        dir,
    };
    let done = archive(&store, commit, &pin, &patched, version, out);
    let _ = fs::remove_dir_all(&store.dir);
    done
}

fn archive(
    store: &Store,
    commit: &str,
    pin: &str,
    patched: &str,
    version: &Version,
    out: &Path,
) -> Result<PathBuf, XtaskError> {
    store.run(&["read-tree", commit])?;
    store.run(&["update-index", "--force-remove", "--", ENGINE])?;
    store.run(&["read-tree", &format!("--prefix={ENGINE}/"), pin])?;
    store.run(&["read-tree", &format!("--prefix={PATCHED}/"), patched])?;
    for engine in [ENGINE, PATCHED] {
        let android = format!(":(glob){engine}/{ANDROID}");
        store.run(&[
            "rm",
            "-q",
            "-f",
            "--cached",
            "--ignore-unmatch",
            "--",
            &android,
        ])?;
    }
    let tree = store.run(&["write-tree"])?;
    store.refuse_private(&tree, &private(&store.root))?;
    let date = store.run(&["show", "-s", "--format=%cI", commit])?;
    let path = out.join(archive_name(version));
    let top = format!("Plumecord-{version}/");
    store.run(&[
        "archive",
        "--format=zip",
        &format!("--mtime={date}"),
        &format!("--prefix={top}"),
        &format!(
            "--add-virtual-file={top}SOURCE-COMMIT.txt:Plumecord {version}, commit {commit}\nvendor/sunbird is Sunbird {pin}\n{PATCHED} is the same with patches/sunbird applied, dist builds from it\nFrida's Android files from web/plugins are left out, Plumecord does not use them\n"
        ),
        &format!("--output={}", path.display()),
        &tree,
    ])?;
    Ok(path)
}
