//! Color themes.
//!
//! Each [`ThemeFamily`] has a light and a dark [`Palette`]. A palette is a
//! small set of named colors that is expanded into a full gpui-component
//! `ThemeConfig`; anything not set falls back to colors the component library
//! derives from these.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// Light, dark, or follow the operating system.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Appearance {
    Light,
    Dark,
    #[default]
    System,
}

impl Appearance {
    pub fn label(self) -> &'static str {
        match self {
            Appearance::Light => "Light",
            Appearance::Dark => "Dark",
            Appearance::System => "System",
        }
    }
}

/// A compact description of a color scheme. All colors are `#rrggbb`.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub name: &'static str,
    pub dark: bool,
    /// Main window background.
    pub bg: &'static str,
    /// Panels, sidebar, table header: one step off the background.
    pub surface: &'static str,
    /// Hover / raised elements: two steps off the background.
    pub raised: &'static str,
    pub border: &'static str,
    pub fg: &'static str,
    pub muted_fg: &'static str,
    /// Accent for primary buttons, selection and focus rings.
    pub primary: &'static str,
    /// Text drawn on top of `primary`.
    pub on_primary: &'static str,
    pub red: &'static str,
    pub orange: &'static str,
    pub yellow: &'static str,
    pub green: &'static str,
    pub cyan: &'static str,
    pub blue: &'static str,
    pub magenta: &'static str,
}

/// A named pair of palettes.
#[derive(Clone, Copy, Debug)]
pub struct ThemeFamily {
    pub id: &'static str,
    pub name: &'static str,
    pub light: Option<Palette>,
    pub dark: Option<Palette>,
}

impl ThemeFamily {
    pub fn palette(&self, dark: bool) -> Option<&Palette> {
        if dark { self.dark.as_ref() } else { self.light.as_ref() }
    }
}

/// The id of the gpui-component built-in theme.
pub const DEFAULT_FAMILY: &str = "default";

pub fn families() -> &'static [ThemeFamily] {
    FAMILIES
}

pub fn family(id: &str) -> &'static ThemeFamily {
    FAMILIES
        .iter()
        .find(|f| f.id == id)
        .unwrap_or(&FAMILIES[0])
}

impl Palette {
    /// Expands the palette into a gpui-component theme JSON object.
    pub fn to_theme_json(&self) -> Value {
        let alpha = |hex: &str, a: u8| format!("{hex}{a:02x}");
        let mut colors = Map::new();
        let mut set = |k: &str, v: String| {
            colors.insert(k.to_string(), Value::String(v));
        };
        let s = |v: &str| v.to_string();

        set("background", s(self.bg));
        set("foreground", s(self.fg));
        set("border", s(self.border));
        set("input.border", s(self.border));
        set("ring", s(self.primary));
        set("caret", s(self.primary));
        set("muted.background", s(self.surface));
        set("muted.foreground", s(self.muted_fg));

        set("primary.background", s(self.primary));
        set("primary.foreground", s(self.on_primary));
        set("secondary.background", s(self.raised));
        set("secondary.foreground", s(self.fg));
        set("secondary.hover.background", s(self.raised));
        set("accent.background", s(self.raised));
        set("accent.foreground", s(self.fg));
        set("selection.background", alpha(self.primary, 0x55));

        set("popover.background", s(if self.dark { self.surface } else { self.bg }));
        set("popover.foreground", s(self.fg));

        set("list.background", s(self.bg));
        set("list.even.background", s(self.bg));
        set("list.head.background", s(self.surface));
        set("list.hover.background", alpha(self.raised, 0xb0));
        set("list.active.background", alpha(self.primary, 0x2c));
        set("list.active.border", alpha(self.primary, 0x99));
        set("list.highlight.foreground", s(self.primary));
        set("table.background", s(self.bg));
        set("table.even.background", s(self.surface));
        set("table.head.background", s(self.surface));
        set("table.head.foreground", s(self.muted_fg));
        set("table.hover.background", alpha(self.raised, 0xb0));
        set("table.active.background", alpha(self.primary, 0x2c));
        set("table.active.border", alpha(self.primary, 0x99));
        set("table.row.border", alpha(self.border, 0x80));

        set("sidebar.background", s(self.surface));
        set("sidebar.foreground", s(self.fg));
        set("sidebar.border", s(self.border));
        set("sidebar.accent.background", s(self.raised));
        set("sidebar.accent.foreground", s(self.fg));
        set("sidebar.primary.background", s(self.primary));
        set("sidebar.primary.foreground", s(self.on_primary));
        set("title_bar.background", s(self.surface));
        set("title_bar.border", s(self.border));
        set("status_bar.background", s(self.surface));
        set("status_bar.border", s(self.border));
        set("tab_bar.background", s(self.surface));
        set("tab_bar.segmented.background", s(self.raised));
        set("tab.background", alpha(self.bg, 0x00));
        set("tab.active.background", s(self.bg));
        set("tab.foreground", s(self.muted_fg));
        set("tab.active.foreground", s(self.fg));

        set("scrollbar.background", alpha(self.bg, 0x00));
        set("scrollbar.thumb.background", alpha(self.muted_fg, 0x66));
        set("scrollbar.thumb.hover.background", alpha(self.muted_fg, 0xaa));
        set("switch.background", s(self.raised));
        set("slider.background", s(self.primary));
        set("slider.thumb.background", s(self.bg));
        set("progress.bar.background", s(self.primary));
        set("skeleton.background", s(self.raised));
        set("window.border", s(self.border));
        set("overlay", s(if self.dark { "#00000099" } else { "#00000040" }));
        set("group_box.background", s(self.surface));
        set("group_box.foreground", s(self.fg));
        set("drag.border", s(self.primary));
        set("drop_target.background", alpha(self.primary, 0x33));
        set("link", s(self.blue));
        set("link.hover", s(self.primary));
        set("link.active", s(self.primary));

        set("base.red", s(self.red));
        set("base.green", s(self.green));
        set("base.blue", s(self.blue));
        set("base.yellow", s(self.yellow));
        set("base.magenta", s(self.magenta));
        set("base.cyan", s(self.cyan));
        set("danger.background", s(self.red));
        set("danger.foreground", s(self.on_primary));
        set("success.background", s(self.green));
        set("success.foreground", s(self.on_primary));
        set("warning.background", s(self.yellow));
        set("warning.foreground", s(self.on_primary));
        set("info.background", s(self.cyan));
        set("info.foreground", s(self.on_primary));
        set("chart.1", s(self.blue));
        set("chart.2", s(self.magenta));
        set("chart.3", s(self.green));
        set("chart.4", s(self.orange));
        set("chart.5", s(self.cyan));
        set("chart.grid", alpha(self.border, 0x99));
        set("chart.bullish", s(self.green));
        set("chart.bearish", s(self.red));

        json!({
            "name": self.name,
            "mode": if self.dark { "dark" } else { "light" },
            "radius": 6,
            "radius.lg": 8,
            "shadow": !self.dark,
            "colors": Value::Object(colors),
        })
    }
}

macro_rules! palette {
    ($name:literal, dark: $dark:literal, bg: $bg:literal, surface: $surface:literal,
     raised: $raised:literal, border: $border:literal, fg: $fg:literal, muted: $muted:literal,
     primary: $primary:literal, on_primary: $on:literal, red: $red:literal,
     orange: $orange:literal, yellow: $yellow:literal, green: $green:literal,
     cyan: $cyan:literal, blue: $blue:literal, magenta: $magenta:literal) => {
        Palette {
            name: $name,
            dark: $dark,
            bg: $bg,
            surface: $surface,
            raised: $raised,
            border: $border,
            fg: $fg,
            muted_fg: $muted,
            primary: $primary,
            on_primary: $on,
            red: $red,
            orange: $orange,
            yellow: $yellow,
            green: $green,
            cyan: $cyan,
            blue: $blue,
            magenta: $magenta,
        }
    };
}

static FAMILIES: &[ThemeFamily] = &[
    ThemeFamily {
        id: DEFAULT_FAMILY,
        name: "Default",
        // The component library's own neutral theme; built in, no palette needed.
        light: None,
        dark: None,
    },
    ThemeFamily {
        id: "solarized",
        name: "Solarized",
        light: Some(palette!("Solarized Light", dark: false,
            bg: "#fdf6e3", surface: "#eee8d5", raised: "#e4ddc8", border: "#d6cfb9",
            fg: "#475b62", muted: "#657b83", primary: "#268bd2", on_primary: "#fdf6e3",
            red: "#dc322f", orange: "#cb4b16", yellow: "#b58900", green: "#859900",
            cyan: "#2aa198", blue: "#268bd2", magenta: "#d33682")),
        dark: Some(palette!("Solarized Dark", dark: true,
            bg: "#002b36", surface: "#073642", raised: "#0d4250", border: "#164f5d",
            fg: "#93a1a1", muted: "#839496", primary: "#268bd2", on_primary: "#fdf6e3",
            red: "#dc322f", orange: "#cb4b16", yellow: "#b58900", green: "#859900",
            cyan: "#2aa198", blue: "#268bd2", magenta: "#d33682")),
    },
    ThemeFamily {
        id: "dracula",
        name: "Dracula",
        light: Some(palette!("Alucard", dark: false,
            bg: "#fffbeb", surface: "#f4efd9", raised: "#e9e3c8", border: "#d9d2b4",
            fg: "#1f1f1f", muted: "#6c664b", primary: "#644ac9", on_primary: "#fffbeb",
            red: "#cb3a2a", orange: "#a34d14", yellow: "#846e15", green: "#14710a",
            cyan: "#036a96", blue: "#644ac9", magenta: "#a3144d")),
        dark: Some(palette!("Dracula", dark: true,
            bg: "#282a36", surface: "#21222c", raised: "#44475a", border: "#3a3c4e",
            fg: "#f8f8f2", muted: "#9ea8c7", primary: "#bd93f9", on_primary: "#282a36",
            red: "#ff5555", orange: "#ffb86c", yellow: "#f1fa8c", green: "#50fa7b",
            cyan: "#8be9fd", blue: "#bd93f9", magenta: "#ff79c6")),
    },
    ThemeFamily {
        id: "gruvbox",
        name: "Gruvbox",
        light: Some(palette!("Gruvbox Light", dark: false,
            bg: "#fbf1c7", surface: "#f2e5bc", raised: "#ebdbb2", border: "#d5c4a1",
            fg: "#3c3836", muted: "#7c6f64", primary: "#076678", on_primary: "#fbf1c7",
            red: "#9d0006", orange: "#af3a03", yellow: "#b57614", green: "#79740e",
            cyan: "#427b58", blue: "#076678", magenta: "#8f3f71")),
        dark: Some(palette!("Gruvbox Dark", dark: true,
            bg: "#282828", surface: "#1d2021", raised: "#3c3836", border: "#3c3836",
            fg: "#ebdbb2", muted: "#a89984", primary: "#fabd2f", on_primary: "#282828",
            red: "#fb4934", orange: "#fe8019", yellow: "#fabd2f", green: "#b8bb26",
            cyan: "#8ec07c", blue: "#83a598", magenta: "#d3869b")),
    },
    ThemeFamily {
        id: "nord",
        name: "Nord",
        light: Some(palette!("Nord Light", dark: false,
            bg: "#eceff4", surface: "#e5e9f0", raised: "#d8dee9", border: "#d0d6e1",
            fg: "#2e3440", muted: "#4c566a", primary: "#5e81ac", on_primary: "#eceff4",
            red: "#bf616a", orange: "#d08770", yellow: "#b48a32", green: "#6f8f57",
            cyan: "#4c8a99", blue: "#5e81ac", magenta: "#b48ead")),
        dark: Some(palette!("Nord", dark: true,
            bg: "#2e3440", surface: "#292e39", raised: "#3b4252", border: "#3b4252",
            fg: "#eceff4", muted: "#9aa5b8", primary: "#88c0d0", on_primary: "#2e3440",
            red: "#bf616a", orange: "#d08770", yellow: "#ebcb8b", green: "#a3be8c",
            cyan: "#8fbcbb", blue: "#81a1c1", magenta: "#b48ead")),
    },
    ThemeFamily {
        id: "catppuccin",
        name: "Catppuccin",
        light: Some(palette!("Catppuccin Latte", dark: false,
            bg: "#eff1f5", surface: "#e6e9ef", raised: "#dce0e8", border: "#ccd0da",
            fg: "#4c4f69", muted: "#6c6f85", primary: "#8839ef", on_primary: "#eff1f5",
            red: "#d20f39", orange: "#fe640b", yellow: "#df8e1d", green: "#40a02b",
            cyan: "#179299", blue: "#1e66f5", magenta: "#ea76cb")),
        dark: Some(palette!("Catppuccin Mocha", dark: true,
            bg: "#1e1e2e", surface: "#181825", raised: "#313244", border: "#313244",
            fg: "#cdd6f4", muted: "#a6adc8", primary: "#cba6f7", on_primary: "#1e1e2e",
            red: "#f38ba8", orange: "#fab387", yellow: "#f9e2af", green: "#a6e3a1",
            cyan: "#94e2d5", blue: "#89b4fa", magenta: "#f5c2e7")),
    },
    ThemeFamily {
        id: "tokyo-night",
        name: "Tokyo Night",
        light: Some(palette!("Tokyo Night Day", dark: false,
            bg: "#e1e2e7", surface: "#d5d6db", raised: "#c8cad3", border: "#c4c8da",
            fg: "#2f55a8", muted: "#5868a6", primary: "#2e7de9", on_primary: "#e1e2e7",
            red: "#f52a65", orange: "#b15c00", yellow: "#8c6c3e", green: "#587539",
            cyan: "#007197", blue: "#2e7de9", magenta: "#9854f1")),
        dark: Some(palette!("Tokyo Night", dark: true,
            bg: "#1a1b26", surface: "#16161e", raised: "#292e42", border: "#292e42",
            fg: "#c0caf5", muted: "#7f88b5", primary: "#7aa2f7", on_primary: "#1a1b26",
            red: "#f7768e", orange: "#ff9e64", yellow: "#e0af68", green: "#9ece6a",
            cyan: "#7dcfff", blue: "#7aa2f7", magenta: "#bb9af7")),
    },
    ThemeFamily {
        id: "one",
        name: "One",
        light: Some(palette!("One Light", dark: false,
            bg: "#fafafa", surface: "#f0f0f1", raised: "#e5e5e6", border: "#dbdbdc",
            fg: "#383a42", muted: "#696c77", primary: "#4078f2", on_primary: "#fafafa",
            red: "#e45649", orange: "#c18401", yellow: "#986801", green: "#50a14f",
            cyan: "#0184bc", blue: "#4078f2", magenta: "#a626a4")),
        dark: Some(palette!("One Dark", dark: true,
            bg: "#282c34", surface: "#21252b", raised: "#2c313a", border: "#3a3f4b",
            fg: "#abb2bf", muted: "#7f848e", primary: "#61afef", on_primary: "#282c34",
            red: "#e06c75", orange: "#d19a66", yellow: "#e5c07b", green: "#98c379",
            cyan: "#56b6c2", blue: "#61afef", magenta: "#c678dd")),
    },
    ThemeFamily {
        id: "rose-pine",
        name: "Rosé Pine",
        light: Some(palette!("Rosé Pine Dawn", dark: false,
            bg: "#faf4ed", surface: "#fffaf3", raised: "#f2e9e1", border: "#dfdad9",
            fg: "#575279", muted: "#797593", primary: "#907aa9", on_primary: "#faf4ed",
            red: "#b4637a", orange: "#d7827e", yellow: "#ea9d34", green: "#286983",
            cyan: "#56949f", blue: "#286983", magenta: "#907aa9")),
        dark: Some(palette!("Rosé Pine", dark: true,
            bg: "#191724", surface: "#1f1d2e", raised: "#26233a", border: "#26233a",
            fg: "#e0def4", muted: "#908caa", primary: "#c4a7e7", on_primary: "#191724",
            red: "#eb6f92", orange: "#ebbcba", yellow: "#f6c177", green: "#31748f",
            cyan: "#9ccfd8", blue: "#31748f", magenta: "#c4a7e7")),
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    fn all_palettes() -> impl Iterator<Item = &'static Palette> {
        families()
            .iter()
            .flat_map(|f| f.light.iter().chain(f.dark.iter()))
    }

    fn parse_hex(hex: &str) -> (f32, f32, f32) {
        let h = hex.trim_start_matches('#');
        assert!(h.len() == 6 || h.len() == 8, "bad color {hex}");
        let c = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).unwrap() as f32 / 255.0;
        (c(0), c(2), c(4))
    }

    fn luminance(hex: &str) -> f32 {
        let lin = |c: f32| {
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        let (r, g, b) = parse_hex(hex);
        0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
    }

    fn contrast(a: &str, b: &str) -> f32 {
        let (la, lb) = (luminance(a), luminance(b));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    }

    #[test]
    fn ids_are_unique_and_lookup_falls_back_to_default() {
        let mut ids: Vec<_> = families().iter().map(|f| f.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), families().len());
        assert_eq!(family("nope").id, DEFAULT_FAMILY);
        assert_eq!(family("dracula").name, "Dracula");
    }

    #[test]
    fn every_custom_family_has_both_modes() {
        for f in families().iter().filter(|f| f.id != DEFAULT_FAMILY) {
            assert!(f.light.is_some_and(|p| !p.dark), "{} light", f.id);
            assert!(f.dark.is_some_and(|p| p.dark), "{} dark", f.id);
        }
    }

    #[test]
    fn palettes_are_valid_hex_and_readable() {
        let mut problems = Vec::new();
        for p in all_palettes() {
            for c in [
                p.bg, p.surface, p.raised, p.border, p.fg, p.muted_fg, p.primary, p.on_primary,
                p.red, p.orange, p.yellow, p.green, p.cyan, p.blue, p.magenta,
            ] {
                parse_hex(c);
            }
            // WCAG AA for body text, and 3:1 for secondary text, on every surface.
            for (surface, surface_name) in [(p.bg, "bg"), (p.surface, "surface")] {
                let c = contrast(p.fg, surface);
                if c < 4.5 {
                    problems.push(format!("{}: fg on {surface_name} is {c:.2}:1", p.name));
                }
                let c = contrast(p.muted_fg, surface);
                if c < 3.0 {
                    problems.push(format!("{}: muted on {surface_name} is {c:.2}:1", p.name));
                }
            }
            let c = contrast(p.on_primary, p.primary);
            if c < 3.0 {
                problems.push(format!("{}: text on primary is {c:.2}:1", p.name));
            }
            if (luminance(p.bg) < 0.2) != p.dark {
                problems.push(format!("{}: mode does not match background", p.name));
            }
        }
        assert!(problems.is_empty(), "palette problems:\n{}", problems.join("\n"));
    }

    #[test]
    fn palettes_expand_to_component_theme_configs() {
        for p in all_palettes() {
            let value = p.to_theme_json();
            let config: gpui_kit::component::ThemeConfig =
                serde_json::from_value(value).expect("valid theme config");
            assert_eq!(config.name.as_ref(), p.name);
            assert_eq!(config.mode.is_dark(), p.dark);
            assert_eq!(config.colors.background.as_deref(), Some(p.bg));
        }
    }

    /// Every key the palette writes must be one the component library reads;
    /// a typo would otherwise be silently ignored.
    #[test]
    fn palette_keys_are_all_recognised() {
        let p = family("dracula").dark.unwrap();
        let value = p.to_theme_json();
        let written = value["colors"].as_object().unwrap();
        let config: gpui_kit::component::ThemeConfig =
            serde_json::from_value(value.clone()).unwrap();
        let round_trip = serde_json::to_value(&config.colors).unwrap();
        for key in written.keys() {
            assert!(
                round_trip.get(key).is_some_and(|v| !v.is_null()),
                "theme key {key:?} is not recognised"
            );
        }
    }
}
