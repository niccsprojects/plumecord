use std::fs;
use std::path::Path;

use plumecord_themes::compile::{Caps, compile, shown};
use plumecord_themes::derive::low_contrast;
use plumecord_themes::theme::{FormatError, merge, parse};

use crate::XtaskError;
use crate::sunbird::io_err;
use crate::tree::digest;

fn refused(path: &Path) -> impl FnOnce(FormatError) -> XtaskError + '_ {
    move |error| XtaskError::Build(format!("{}: {error}", path.display()))
}

fn installed(family: &str) -> Option<String> {
    (!family.is_empty()).then(|| family.to_owned())
}

pub fn theme_compile(file: &Path, look: Option<&Path>) -> Result<(), XtaskError> {
    let read = |path: &Path| fs::read(path).map_err(io_err(path.display().to_string()));
    let mut bytes = read(file)?;
    let mut theme = parse(&bytes).map_err(refused(file))?;
    if let Some(look) = look {
        let extra = read(look)?;
        theme = merge(&theme, &parse(&extra).map_err(refused(look))?);
        bytes.extend(extra);
    }
    print!("{}", compile(&theme, &digest(&bytes), &installed));
    for line in shown(&theme, &Caps::ALL, &installed).lines() {
        eprintln!("{line}");
    }
    for (front, back, ratio) in low_contrast(&theme, None) {
        eprintln!("Low contrast: {front} on {back} is {ratio:.2}");
    }
    Ok(())
}
