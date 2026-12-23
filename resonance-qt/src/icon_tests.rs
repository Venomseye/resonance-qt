//! Every icon name used by the C++ UI must be bundled in `resources.qrc` and
//! point at an existing, tintable SVG (so no button is ever blank).
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

fn icon_names_in_sources() -> BTreeSet<String> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("cpp");
    let mut names = BTreeSet::new();
    for entry in fs::read_dir(dir).unwrap().flatten() {
        let text = fs::read_to_string(entry.path()).unwrap_or_default();
        for word in text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-')) {
            if word.ends_with("-symbolic") && word.len() > "-symbolic".len() {
                names.insert(word.to_string());
            }
        }
    }
    names
}

#[test]
fn every_icon_used_is_bundled() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let qrc = fs::read_to_string(root.join("resources.qrc")).unwrap();
    let names = icon_names_in_sources();
    assert!(names.len() > 20, "found only {} icon names", names.len());
    for n in &names {
        let alias = format!("alias=\"{n}.svg\">");
        let start = qrc
            .find(&alias)
            .unwrap_or_else(|| panic!("icon {n} is not in resources.qrc"));
        let rest = &qrc[start + alias.len()..];
        let file = &rest[..rest.find("</file>").unwrap()];
        let svg = root.join(file);
        let content = fs::read_to_string(&svg).unwrap_or_else(|_| panic!("{} is missing", svg.display()));
        assert!(
            content.contains("<svg") && content.contains("<path"),
            "{n} is not a usable SVG"
        );
    }
}

#[test]
fn every_bundled_file_exists() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let qrc = fs::read_to_string(root.join("resources.qrc")).unwrap();
    for part in qrc.split("<file ").skip(1) {
        let file = part.split('>').nth(1).unwrap().split('<').next().unwrap();
        assert!(
            root.join(file).exists(),
            "{file} listed in resources.qrc does not exist"
        );
    }
}
