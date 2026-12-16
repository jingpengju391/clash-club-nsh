use super::*;

const TIDE: &str = include_str!("../../themes/tidal.theme.js");

#[test]
fn author_code_is_compiled_once_and_only_data_is_installed() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("test.theme.js");
    std::fs::write(&path, TIDE)?;
    let plugin = inspect(&path)?;
    let layouts = plugin.layouts.as_ref().unwrap();
    assert_ne!(layouts.compact, layouts.wide);
    assert!(matches!(plugin.chart, Plot::Custom(_)));
    let shell = plugin.shell.as_ref().unwrap();
    assert_ne!(shell.wide, shell.compact);
    assert!(
        shell
            .wide
            .pages
            .contains_key(&crate::engine::events::Page::Proxies)
    );
    let installed = Store::default().select(&plugin);
    installed.save(dir.path())?;
    std::fs::remove_file(path)?;
    let text = std::fs::read_to_string(dir.path().join(STORE))?;
    assert!(!text.contains("defineTheme"));
    let restored = Store::load(dir.path())?;
    assert_eq!(restored.active(), &plugin);
    let updated = compiler::compile(&TIDE.replace("1.0.0", "1.1.0"))?;
    let replaced = restored.select(&updated);
    assert_eq!(replaced.plugins.len(), 1);
    assert_eq!(replaced.active().version, "1.1.0");
    let fallback = replaced.remove(&updated.id);
    assert_eq!(fallback.active(), &BUILTINS[0]);
    assert!(fallback.plugins.is_empty());
    for preset in BUILTINS.iter() {
        let saved = restored.select(preset);
        saved.save(dir.path())?;
        let after = Store::load(dir.path())?;
        assert_eq!(after.active(), preset);
        assert_eq!(after.plugins.len(), 1);
    }
    Ok(())
}

#[test]
fn malformed_plugins_are_rejected_before_saving() -> Result<()> {
    for source in [
        "invalid(".to_owned(),
        "defineTheme({})".into(),
        TIDE.replace("apiVersion: 1", "apiVersion: 2"),
        TIDE.replace("example.tidal", "builtin:classic"),
        TIDE.replace("16px", "90px"),
        TIDE.replace("ui.slot('switches')", "ui.slot('modes')"),
        TIDE.replace("ui.slot('switches')", "ui.nav('unknown')"),
        TIDE.replace("ui.slot('switches')", "ui.chart('lines', 900)"),
        TIDE.replace("ui.slot('switches')", "ui.page()"),
        TIDE.replace(
            "ui.slot('switches')",
            "ui.row(...Array(25).fill(ui.metric('mode')))",
        ),
        TIDE.replace("ui.page()", "ui.spacer()"),
        TIDE.replace("ui.page()", "ui.row(ui.page(),ui.page())"),
        TIDE.replace("width: 218", "width: 4000"),
        TIDE.replace("down, 2.5", "down, 200"),
        TIDE.replace("0.59, -0.56", "0.59, -4"),
        TIDE.replace("#194ded", "banana"),
        format!("{TIDE}\ndefineTheme({{}})"),
    ] {
        assert!(
            compiler::compile(&source).is_err(),
            "unexpected valid plugin: {source}"
        );
    }
    let dir = tempfile::tempdir()?;
    let store = Store::default().select(&compiler::compile(TIDE)?);
    store.save(dir.path())?;
    let mut invalid = store.clone();
    invalid.plugins[0].name.clear();
    assert!(invalid.save(dir.path()).is_err());
    assert_eq!(Store::load(dir.path())?, store);
    Ok(())
}

#[test]
fn theme_context_is_bounded_and_does_not_expose_host_apis() -> Result<()> {
    compiler::compile(&format!(
        "if (typeof process !== 'undefined' || typeof require !== 'undefined' || typeof fetch !== 'undefined' || typeof navigator !== 'undefined') throw Error();\n{TIDE}"
    ))?;
    let start = std::time::Instant::now();
    assert!(compiler::compile("for (;;) {}").is_err());
    assert!(start.elapsed() < std::time::Duration::from_secs(5));
    Ok(())
}

#[test]
fn bundled_examples_use_the_same_contract_as_external_scripts() -> Result<()> {
    let dir = tempfile::tempdir()?;
    assert_eq!(EXAMPLES.len(), 3);
    for (example, expected) in EXAMPLES.iter() {
        let file = dir.path().join(example.filename());
        export_example(*example, &file)?;
        assert_eq!(inspect(&file)?, *expected);
        assert!(expected.shell.is_some() && expected.nodes.is_some());
    }
    let file = dir.path().join("unrelated.js");
    std::fs::write(&file, include_str!("../../themes/minimal.theme.js"))?;
    let plugin = inspect(&file)?;
    assert!(plugin.shell.is_some() && plugin.layouts.is_none());
    let installed = Store::default().select(&plugin);
    installed.save(dir.path())?;
    std::fs::write(&file, "throw Error('changed after install')")?;
    assert_eq!(Store::load(dir.path())?, installed);
    std::fs::write(&file, vec![b' '; 128 * 1024 + 1])?;
    assert!(inspect(&file).is_err());
    std::fs::write(&file, [0xff])?;
    assert!(inspect(&file).is_err());
    assert!(export_example(Example::Pulse, &dir.path().join("config.yaml")).is_err());
    Ok(())
}

#[test]
fn invalid_window_and_node_templates_fail_before_preview() {
    for (from, to) in [
        ("'state', 'name', 'protocol'", "'state', 'state', 'name'"),
        ("compact ? 1 : 2", "compact ? 0 : 2"),
        ("ui.page()", "ui.when('dark',ui.page(),ui.spacer())"),
        ("proxies: ui.row", "themes: ui.row"),
        ("ui.slot('power')", "ui.page()"),
    ] {
        let js = TIDE.replace(from, to);
        assert_ne!(js, TIDE, "test fixture missing {from}");
        assert!(compiler::compile(&js).is_err(), "accepted {to}");
    }
    let e = compiler::compile("throw Error('bad layout')").unwrap_err();
    assert!(e.to_string().contains("bad layout"));
}

#[test]
fn only_unmodified_sunset_loses_the_log_tab() -> Result<()> {
    use crate::engine::events::Page;
    let dir = tempfile::tempdir()?;
    let source = Example::Sunset.source();
    let current = compiler::compile(source)?;
    let mut old = compiler::compile(&source.replace("'1.0.1'", "'1.0.0'").replace(
        "'connections', 'settings'",
        "'connections', 'logs', 'settings'",
    ))?;
    let has_logs = |frame: &Frame| {
        frame.top.iter().any(|w| {
            matches!(
                w,
                Widget::Link {
                    page: Page::Logs,
                    ..
                }
            )
        })
    };
    for compact in [false, true] {
        assert!(has_logs(old.shell.as_ref().unwrap().at(compact)));
        assert!(!has_logs(current.shell.as_ref().unwrap().at(compact)));
    }
    let tidal = compiler::compile(TIDE)?;
    assert!(has_logs(&tidal.shell.as_ref().unwrap().wide));
    let base = Store::default().select(&tidal);
    base.select(&old).save(dir.path())?;
    assert_eq!(Store::load(dir.path())?, base.select(&current));
    old.name = "我的日落".into();
    let custom = base.select(&old);
    custom.save(dir.path())?;
    assert_eq!(Store::load(dir.path())?, custom);
    Ok(())
}

#[test]
fn sunset_round_trips_and_validates_layout_extensions() -> Result<()> {
    let source = include_str!("../../themes/sunset.theme.js");
    let plugin = compiler::compile(source)?;
    assert!(plugin.full_bleed);
    let layout = plugin.layouts.as_ref().unwrap();
    for items in [&layout.compact, &layout.wide] {
        assert!(matches!(
            items[0],
            Widget::Banner {
                artwork: Artwork::Sunset,
                ..
            }
        ));
        assert!(items.iter().any(Widget::needs_routes));
    }
    let dir = tempfile::tempdir()?;
    let store = Store::default().select(&plugin);
    store.save(dir.path())?;
    assert_eq!(Store::load(dir.path())?, store);
    for (from, to) in [
        ("'sunset',", "'file:///tmp/background.jpg',"),
        ("widthPercent: 40", "widthPercent: 101"),
        ("widthPercent: 30", "widthPercent: 30, width: 5"),
        ("ui.slot('brand')", "ui.slot('routes')"),
        (
            "ui.slot('engine')",
            "ui.banner('sunset', ui.slot('engine'))",
        ),
        ("ui.counter('upload')", "ui.counter('profile')"),
    ] {
        let js = source.replace(from, to);
        assert_ne!(source, js);
        assert!(
            compiler::compile(&js).is_err(),
            "unexpected valid widget: {to}"
        );
    }
    Ok(())
}

#[test]
fn author_guide_examples_compile_with_the_import_runtime() -> Result<()> {
    let mut scripts = include_str!("../../themes/README.md")
        .split("```js")
        .skip(1)
        .map(|s| s.split_once("```").unwrap().0);
    let plugin = scripts.next().unwrap();
    let graph = scripts.next().unwrap();
    let example = compiler::compile(plugin)?;
    assert!(example.shell.is_some() && example.layouts.is_some());
    let with_chart = plugin.replace("apiVersion: 1,", "apiVersion: 1, chart: draw,");
    assert!(matches!(
        compiler::compile(&format!("{graph}\n{with_chart}"))?.chart,
        Plot::Custom(_)
    ));
    Ok(())
}
