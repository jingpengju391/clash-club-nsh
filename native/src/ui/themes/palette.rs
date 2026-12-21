use super::*;

fn mix(a: AdaptiveColor, b: AdaptiveColor, amount: f32) -> AdaptiveColor {
    AdaptiveColor::new(
        b.light.mix_oklab(a.light, amount),
        b.dark.mix_oklab(a.dark, amount),
    )
}

pub(super) fn legible(fg: AdaptiveColor, bg: AdaptiveColor, minimum: f32) -> AdaptiveColor {
    fn adjust(fg: Hsla, bg: Hsla, minimum: f32) -> Hsla {
        let solid = fg.alpha(1.);
        if solid.contrast_ratio(bg) >= minimum {
            return solid;
        }
        let fallback = bg.readable_text();
        for i in 1..=10 {
            let candidate = fallback.mix_oklab(solid, i as f32 / 10.);
            if candidate.contrast_ratio(bg) >= minimum {
                return candidate;
            }
        }
        fallback
    }
    AdaptiveColor::new(
        adjust(fg.light, bg.light, minimum),
        adjust(fg.dark, bg.dark, minimum),
    )
}

impl Palette {
    pub(super) fn for_plugin(plugin: &Plugin) -> (Self, f32) {
        Self::for_plugin_with_accent(plugin, None)
    }

    pub(super) fn for_plugin_with_accent(
        plugin: &Plugin,
        system_accent: Option<AdaptiveColor>,
    ) -> (Self, f32) {
        let base = Self::classic();
        if plugin.id == BUILTINS[0].id {
            return (base, 12.);
        }
        let Ok(theme) = nsh_base::Theme::from_json(&plugin.json()) else {
            return (base, 12.);
        };
        let explicit = |key: &str, fallback: AdaptiveColor| {
            let vars = &plugin.css_vars;
            let value = theme.color(key).unwrap_or(fallback);
            let has = |mode: &str| vars["theme"][key].is_string() || vars[mode][key].is_string();
            AdaptiveColor::new(
                if has("light") {
                    value.light
                } else {
                    fallback.light
                },
                if has("dark") {
                    value.dark
                } else {
                    fallback.dark
                },
            )
        };
        let solid = |color: AdaptiveColor| color.map(|v| v.alpha(1.));
        let background = solid(theme.background);
        let surface = solid(explicit("card", background));
        let ink = legible(theme.foreground, surface, 5.);
        let deepen_for_white = |color: Hsla| {
            let white = Hsla::white();
            if color.contrast_ratio(white) >= 4.5 || color.l > 0.72 {
                return color;
            }
            let black = Hsla::black();
            for i in 1..=10 {
                let candidate = color.mix_oklab(black, i as f32 * 0.05);
                if candidate.contrast_ratio(white) >= 4.5 {
                    return candidate;
                }
            }
            color
        };
        let accent_source = if plugin.system_accent {
            system_accent
                .map(|c| AdaptiveColor::new(deepen_for_white(c.light), deepen_for_white(c.dark)))
                .unwrap_or(theme.primary)
        } else {
            theme.primary
        };
        let primary = legible(accent_source, surface, 3.);
        let tint = explicit("accent", mix(surface, primary, 0.13));
        let rail = solid(explicit("sidebar", mix(surface, ink, 0.04)));
        let rail_ink = legible(explicit("sidebar-foreground", ink), rail, 7.);
        let rail_selected = explicit("sidebar-accent", mix(rail, rail_ink, 0.12));
        let good = legible(explicit("positive", base.good), surface, 4.5);
        let danger = legible(explicit("destructive", base.danger), surface, 4.5);
        let palette = Self {
            canvas: background,
            surface,
            ink,
            primary,
            on_primary: legible(explicit("primary-foreground", surface), primary, 4.5),
            accent: legible(explicit("accent-foreground", primary), tint, 4.5),
            selected_edge: legible(explicit("ring", primary), surface, 3.),
            tint,
            inset: explicit("muted", mix(surface, ink, 0.065)),
            hover: explicit("secondary", mix(surface, ink, 0.105)),
            border: explicit("border", mix(surface, ink, 0.15)),
            outline: explicit("input", mix(surface, ink, 0.24)),
            muted: legible(
                explicit("muted-foreground", mix(surface, ink, 0.68)),
                surface,
                4.5,
            ),
            switch_off: legible(mix(surface, ink, 0.50), surface, 3.),
            thumb: base.thumb,
            good,
            ok_bg: mix(surface, good, 0.12),
            danger,
            danger_bg: mix(surface, danger, 0.12),
            rail,
            rail_ink,
            rail_muted: legible(mix(rail, rail_ink, 0.73), rail, 4.5),
            rail_inset: mix(rail, rail_ink, 0.075),
            rail_line: explicit("sidebar-border", mix(rail, rail_ink, 0.18)),
            rail_accent: legible(
                explicit("sidebar-primary", accent_source),
                rail_selected,
                4.5,
            ),
            rail_selected,
            rail_off: legible(mix(rail, rail_ink, 0.5), rail, 3.),
            scrim: base.scrim,
            download: legible(explicit("chart-1", primary), surface, 4.5),
            upload: legible(explicit("chart-2", good), surface, 4.5),
        };
        (palette, theme.radius.0.clamp(0., 24.))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_controls_stay_readable_in_both_appearances() {
        let mut flat = EXAMPLES[0].1.clone();
        flat.css_vars = json!({"theme":{"primary":"#999999","primary-foreground":"#999999",
            "foreground":"#999999","card":"#999999","muted-foreground":"#999999",
            "sidebar":"#999999","sidebar-foreground":"#999999"}});
        for plugin in BUILTINS
            .iter()
            .chain(EXAMPLES.iter().map(|(_, p)| p))
            .chain([&flat])
        {
            let (p, _) = Palette::for_plugin(plugin);
            for (role, fg, bg) in [
                ("title", p.ink, p.surface),
                ("byline", p.muted, p.surface),
                ("apply", p.on_primary, p.primary),
                ("sidebar", p.rail_ink, p.rail),
                ("download", p.download, p.surface),
                ("upload", p.upload, p.surface),
            ] {
                for (text, surface) in [(fg.light, bg.light), (fg.dark, bg.dark)] {
                    let ratio = text.contrast_ratio(surface);
                    assert!(ratio >= 4.5, "{} {role}: {ratio}", plugin.name);
                }
            }
        }
    }
}
