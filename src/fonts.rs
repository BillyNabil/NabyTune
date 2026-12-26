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

#[cfg_attr(not(windows), allow(dead_code))]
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

/// What Linux gets: the text and icon fonts travel with the program.
#[cfg(not(windows))]
const BUNDLED: Families = Families {
    icons: "NabyTune Icons",
    text: "Inter",
    display: "Inter",
};

#[cfg(not(windows))]
pub(super) fn bundled() -> Vec<std::borrow::Cow<'static, [u8]>> {
    [
        &include_bytes!("../assets/fonts/nabytune-icons.ttf")[..],
        &include_bytes!("../assets/fonts/Inter-Regular.ttf")[..],
        &include_bytes!("../assets/fonts/Inter-Medium.ttf")[..],
        &include_bytes!("../assets/fonts/Inter-SemiBold.ttf")[..],
        &include_bytes!("../assets/fonts/Inter-Bold.ttf")[..],
    ]
    .map(Into::into)
    .to_vec()
}

/// The fonts Windows ships that a few designs ask for by name, and what stands in for each
/// elsewhere, best first.
#[cfg(not(windows))]
static STAND_INS: OnceLock<Vec<(&'static str, &'static str)>> = OnceLock::new();
#[cfg(not(windows))]
const SIMILAR: [(&str, &[&str]); 5] = [
    ("Georgia", &["Georgia", "Gelasio", "Noto Serif", "Liberation Serif", "DejaVu Serif"]),
    (
        "Consolas",
        &[
            "Consolas",
            "Inconsolata",
            "JetBrains Mono",
            "Noto Sans Mono",
            "Liberation Mono",
            "DejaVu Sans Mono",
        ],
    ),
    (
        "Courier New",
        &[
            "Courier New",
            "Liberation Mono",
            "Courier Prime",
            "Noto Sans Mono",
            "DejaVu Sans Mono",
        ],
    ),
    ("Impact", &["Impact", "Anton", "Oswald", "League Gothic", "Inter"]),
    ("Bahnschrift", &["Bahnschrift", "DIN", "Barlow", "Roboto Condensed", "Inter"]),
];

/// The family to ask for where the design names `wanted`.
#[cfg(not(windows))]
pub(super) fn family(wanted: &'static str) -> &'static str {
    STAND_INS
        .get()
        .and_then(|all| all.iter().find(|(name, _)| *name == wanted))
        .map_or(wanted, |(_, found)| found)
}
#[cfg(windows)]
pub(super) fn family(wanted: &'static str) -> &'static str {
    wanted
}

static FAMILIES: OnceLock<Families> = OnceLock::new();
pub(super) fn initialize(names: &[String]) {
    #[cfg(windows)]
    FAMILIES.get_or_init(|| select(names));
    #[cfg(not(windows))]
    {
        FAMILIES.get_or_init(|| BUNDLED);
        STAND_INS.get_or_init(|| {
            let has = |name: &str| names.iter().any(|n| n.eq_ignore_ascii_case(name));
            SIMILAR
                .iter()
                .map(|(wanted, all)| (*wanted, all.iter().copied().find(|n| has(n)).unwrap_or("Inter")))
                .collect()
        });
    }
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
