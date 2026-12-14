//! Applies the selected theme family and appearance to the component library.

use std::rc::Rc;

use gpui_kit::component::{Theme, ThemeConfig, ThemeRegistry};
use gpui_kit::{App, WindowAppearance};

use crate::settings::Settings;
use crate::themes::{self, Appearance};

/// Whether the settings resolve to dark mode given the window's appearance.
pub fn wants_dark(appearance: Appearance, window: WindowAppearance) -> bool {
    match appearance {
        Appearance::Light => false,
        Appearance::Dark => true,
        Appearance::System => matches!(
            window,
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ),
    }
}

/// Builds the component theme config for a family and mode.
pub fn config_for(family_id: &str, dark: bool, cx: &App) -> Rc<ThemeConfig> {
    let family = themes::family(family_id);
    if let Some(palette) = family.palette(dark) {
        match serde_json::from_value::<ThemeConfig>(palette.to_theme_json()) {
            Ok(config) => return Rc::new(config),
            Err(err) => eprintln!("perf-mon: theme {} is invalid: {err}", palette.name),
        }
    }
    let registry = ThemeRegistry::global(cx);
    if dark {
        registry.default_dark_theme().clone()
    } else {
        registry.default_light_theme().clone()
    }
}

pub fn apply(settings: &Settings, window: WindowAppearance, cx: &mut App) {
    let dark = wants_dark(settings.appearance, window);
    let config = config_for(&settings.theme, dark, cx);
    Theme::update(cx, |theme| theme.apply_config(&config));
}
