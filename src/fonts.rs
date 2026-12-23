//! Pick fonts once from the same DirectWrite collection GPUI uses. No font downloads
//! or changes to Windows are needed on machines without the Windows 11 families.
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Families {
    icons: &'static str,
    text: &'static str,
    display: &'static str,
}

const LEGACY: Families = Families {
    icons: "Segoe MDL2 Assets",
    text: "Segoe UI",
    display: "Segoe UI",
};

fn select(names: &[String]) -> Families {
    let has = |name: &str| names.iter().any(|family| family.eq_ignore_ascii_case(name));
    let variable = has("Segoe UI Variable");
    Families {
        icons: if has("Segoe Fluent Icons") {
            "Segoe Fluent Icons"
        } else {
            LEGACY.icons
        },
        text: if variable || has("Segoe UI Variable Text") {
            "Segoe UI Variable Text"
        } else {
            LEGACY.text
        },
        display: if variable || has("Segoe UI Variable Display") {
            "Segoe UI Variable Display"
        } else {
            LEGACY.display
        },
    }
}

static FAMILIES: OnceLock<Families> = OnceLock::new();
pub(super) fn initialize(names: &[String]) {
    FAMILIES.get_or_init(|| select(names));
}

pub(super) fn icon_font() -> &'static str {
    FAMILIES.get().unwrap_or(&LEGACY).icons
}
pub(super) fn text_font() -> &'static str {
    FAMILIES.get().unwrap_or(&LEGACY).text
}
pub(super) fn display_font() -> &'static str {
    FAMILIES.get().unwrap_or(&LEGACY).display
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_10_and_incomplete_font_collections() {
        assert_eq!(select(&["Segoe UI".into(), "Segoe MDL2 Assets".into()]), LEGACY);
        assert_eq!(select(&[]), LEGACY);
        let mixed = select(&["segoe FLUENT icons".into()]);
        assert_eq!(mixed.icons, "Segoe Fluent Icons");
        assert_eq!(mixed.text, LEGACY.text);
        let modern = select(&["Segoe Fluent Icons".into(), "Segoe UI Variable".into()]);
        assert_eq!(modern.icons, "Segoe Fluent Icons");
        assert_eq!(modern.display, "Segoe UI Variable Display");
        assert_eq!(modern.text, "Segoe UI Variable Text");
    }
}
