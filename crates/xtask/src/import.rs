use std::path::{Path, PathBuf};

use plumecord_import::{Install, Kind, Roots, Target, bundled_off, find, plan, read, render};

use crate::XtaskError;
use crate::dist::load_modules;
use crate::sunbird::root;

fn given(settings: &Path) -> Install {
    let base = settings
        .parent()
        .and_then(Path::parent)
        .map_or_else(PathBuf::new, Path::to_path_buf);
    Install {
        kind: Kind::Vencord,
        settings: settings.to_path_buf(),
        themes: base.join("themes"),
    }
}

pub fn report(from: Option<&Path>) -> Result<(), XtaskError> {
    let installs = from.map_or_else(|| find(&Roots::from_env()), |path| vec![given(path)]);
    if installs.is_empty() {
        return Err(XtaskError::Build(
            "no Vencord, Equicord, Vesktop or Equibop settings were found".to_owned(),
        ));
    }
    let index = load_modules(&root().join("modules"))?;
    let plugins = bundled_off(&index);
    let target = Target {
        index: &index,
        plugins: &plugins,
        specs: None,
    };
    for install in &installs {
        let setup = read(install)
            .map_err(|err| XtaskError::Build(format!("{}: {err}", install.kind.name())))?;
        if installs.len() > 1 {
            println!("# {}\n", install.kind.name());
        }
        print!("{}", render(&plan(&setup, &target).report));
    }
    Ok(())
}
