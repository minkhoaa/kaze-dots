#![deny(clippy::unwrap_used)]

use kaze_core::core::poll_source::PollSource;
use kaze_launcher::{
    dmenu_cli,
    dmenu_ipc::DmenuIpc,
    dmenu_provider::DmenuProvider,
    launcher_provider::{Activation, LauncherProvider},
    plugin_launcher_provider::PluginLauncherProvider,
};
use std::{error::Error, io, thread};

#[test]
fn dmenu_cli_and_listener_preserve_tab_subtitle_and_unicode() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("menu.sock");
    let mut listener = DmenuIpc::bind(&path)?;
    let client = thread::spawn(move || -> io::Result<Vec<u8>> {
        let mut output = Vec::new();
        let selected = dmenu_cli::run(
            &path,
            "Pick:",
            "caf\u{e9}\tsecond line\nother\n".as_bytes(),
            &mut output,
        )?;
        if !selected {
            return Err(io::Error::other("selection cancelled"));
        }
        Ok(output)
    });
    for _ in 0..12 {
        let mut fds = Vec::new();
        let start = listener.add_poll_fds(&mut fds);
        let deadline = listener.poll_timeout_ms();
        let timeout = if deadline < 0 { 200 } else { deadline.min(200) };
        assert!(unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout) } >= 0);
        listener.dispatch(&fds, start);
        if let Some(request) = listener.take_requests().pop() {
            assert_eq!(request.prompt, "Pick:");
            let results = request.provider.query("second");
            assert_eq!(results[0].title, "caf\u{e9}");
            let Some(Activation::Select(text)) = request.provider.activate(&results[0]) else {
                return Err("expected selection".into());
            };
            assert!(listener.complete(request.token, Some(&text)));
        }
        if client.is_finished() {
            break;
        }
    }
    drop(listener);
    assert_eq!(
        client.join().map_err(|_| "client panicked")??,
        "caf\u{e9}\tsecond line\n".as_bytes()
    );
    Ok(())
}

#[test]
fn dmenu_tokens_are_substituted_once_and_plugin_results_reject_stale_generations(
) -> Result<(), Box<dyn Error>> {
    let mut provider = DmenuProvider::new("test", "".into(), "".into());
    provider.execute = Some("show {selection} {query}".into());
    provider.replace_candidates(b"{query}\n");
    let results = provider.query("query");
    assert_eq!(
        provider.activate(&results[0]),
        Some(Activation::RunCommand("show '{query}' 'query'".into()))
    );
    let mut plugin = PluginLauncherProvider::new("plugin:test".into(), "x".into());
    let older = plugin.begin_query("a").ok_or("first generation")?;
    let newer = plugin.begin_query("b").ok_or("second generation")?;
    assert!(!plugin.finish_query(older, results.clone()));
    assert!(plugin.loading());
    assert!(plugin.finish_query(newer, results));
    assert_eq!(plugin.query("b").len(), 1);
    Ok(())
}

#[test]
fn dmenu_ipc_newer_client_supersedes_active_choosing_session() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("supersede.sock");
    let mut listener = DmenuIpc::bind(&path)?;

    let path_a = path.clone();
    let client_a = thread::spawn(move || -> io::Result<bool> {
        let mut out = Vec::new();
        dmenu_cli::run(&path_a, "Display >", "one\n".as_bytes(), &mut out)
    });

    let mut req_a = None;
    for _ in 0..20 {
        let mut fds = Vec::new();
        let start = listener.add_poll_fds(&mut fds);
        assert!(unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, 50) } >= 0);
        listener.dispatch(&fds, start);
        if let Some(req) = listener.take_requests().pop() {
            req_a = Some(req);
            break;
        }
    }
    let req_a = req_a.ok_or("client A request missing")?;
    assert_eq!(req_a.prompt, "Display >");

    let path_b = path.clone();
    let client_b = thread::spawn(move || -> io::Result<(bool, Vec<u8>)> {
        let mut out = Vec::new();
        let ok = dmenu_cli::run(&path_b, "Mirror >", "Focus\nScan\n".as_bytes(), &mut out)?;
        Ok((ok, out))
    });

    let mut req_b = None;
    for _ in 0..20 {
        let mut fds = Vec::new();
        let start = listener.add_poll_fds(&mut fds);
        assert!(unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, 50) } >= 0);
        listener.dispatch(&fds, start);
        if let Some(req) = listener.take_requests().pop() {
            req_b = Some(req);
            break;
        }
    }
    let req_b = req_b.ok_or("client B request missing")?;
    assert_eq!(req_b.prompt, "Mirror >");
    assert!(!client_a.join().map_err(|_| "client A panicked")??);

    assert!(listener.complete(req_b.token, Some("Scan")));
    for _ in 0..20 {
        let mut fds = Vec::new();
        let start = listener.add_poll_fds(&mut fds);
        assert!(unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, 50) } >= 0);
        listener.dispatch(&fds, start);
        if client_b.is_finished() {
            break;
        }
    }
    drop(listener);
    let (ok_b, out_b) = client_b.join().map_err(|_| "client B panicked")??;
    assert!(ok_b);
    assert_eq!(out_b, b"Scan\n");
    Ok(())
}
