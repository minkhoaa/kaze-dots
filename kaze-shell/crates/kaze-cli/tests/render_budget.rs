use kaze_core::{
    AppState, Config, DesktopApp, KazeExtension, LayoutPreset, OutputInfo, ShellContext,
    SurfaceSpec,
};
use kaze_ext_cc::ControlCenterExtension;
use kaze_ext_launcher::LauncherExtension;
use kaze_ui::render::Renderer;
use std::hint::black_box;
use std::time::{Duration, Instant};

#[test]
#[ignore = "manual release-build frame timing on an otherwise idle machine"]
fn warm_overlay_frame_budget() {
    let mut config = Config::default();
    config.layout.preset = LayoutPreset::Island;
    config.launcher.max_rows = 8;
    let mut state = AppState::new(config);
    let name = "Virtual-1".to_string();
    state.outputs.insert(
        name.clone(),
        OutputInfo {
            name: name.clone(),
            width: 1920,
            height: 1080,
            scale: 1,
            ..OutputInfo::default()
        },
    );
    state.focused_monitor = Some(name);
    state.desktop_apps = (0..12)
        .map(|i| DesktopApp {
            id: format!("fixture-{i}.desktop"),
            name: format!("Tr\u{ec}nh ph\u{e1}t nh\u{1ea1}c {i}"),
            generic_name: String::new(),
            comment: String::new(),
            keywords: String::new(),
            exec: "true".into(),
            icon: "audio-volume-high".into(),
            startup_wm_class: String::new(),
            terminal: false,
            categories: vec!["AudioVideo".into()],
            actions: Vec::new(),
        })
        .collect();

    let mut cc = ControlCenterExtension::new();
    let mut launcher = LauncherExtension::new();
    let mut ctx = ShellContext::new(&mut state);
    cc.on_ipc("cc-open", &[], &mut ctx);
    launcher.on_ipc("launcher-open", &[], &mut ctx);
    let mut cc = cc
        .surfaces()
        .into_iter()
        .next()
        .expect("Control Center surface");
    cc.height = cc.height.max(560);
    let launcher = launcher
        .surfaces()
        .into_iter()
        .next()
        .expect("Launcher surface");
    let slowest = [&cc, &launcher]
        .map(|spec| {
            let p95 = render_p95(spec);
            eprintln!(
                "{} {}x{}: warm render p95 {:.3} ms",
                spec.namespace,
                spec.width,
                spec.height,
                p95.as_secs_f64() * 1000.0
            );
            p95
        })
        .into_iter()
        .max()
        .expect("two timed surfaces");
    assert!(
        slowest < Duration::from_millis(3),
        "warm render exceeded 3 ms: {slowest:?}"
    );
}

fn render_p95(spec: &SurfaceSpec) -> Duration {
    let mut renderer = Renderer::with_fonts("CaskaydiaCove Nerd Font", "Rubik", "Rubik");
    let mut dst = vec![0; (spec.width * spec.height * 4) as usize];
    for _ in 0..8 {
        renderer.render_spec_scaled(spec, (spec.width, spec.height), 1.0, &mut dst);
    }
    let mut samples = [Duration::ZERO; 120];
    for sample in &mut samples {
        let start = Instant::now();
        renderer.render_spec_scaled(
            black_box(spec),
            (spec.width, spec.height),
            1.0,
            black_box(&mut dst),
        );
        *sample = start.elapsed();
    }
    samples.sort_unstable();
    samples[113]
}
