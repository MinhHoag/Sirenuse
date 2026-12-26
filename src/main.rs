#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod bridge;
mod demo;
mod placement;
mod lyrics;
mod update;
use sirenuse_core::{
    clock::{OffsetStore, PlaybackClock},
    ipc::{self, *},
    model::{PlaybackSnapshot, PlaybackStatus},
    settings::{BehaviorMode, Hotkeys, Settings},
    smart_policy::*,
};
use sirenuse_island::{Action, Island};
use sirenuse_win::{
    fullscreen,
    smtc::{self, SmtcEvent, SmtcWorker},
    tray::{Tray, TrayAction},
};
use std::{
    io,
    net::TcpListener,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, POINT},
        System::{
            Console::{ATTACH_PARENT_PROCESS, AttachConsole},
            Threading::CreateMutexW,
        },
        UI::{
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, VK_CONTROL, VK_LBUTTON, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
                VK_TAB,
            },
            WindowsAndMessaging::GetCursorPos,
        },
    },
    core::w,
};

fn main() {
    let _console_handles = if std::env::args_os().len() > 1 {
        attach_cli_console()
    } else {
        Vec::new()
    };
    if let Err(e) = run() {
        eprintln!("Sirenuse: {e}");
        std::process::exit(1);
    }
}
// AttachConsole replaces standard handles, so keep redirected output connected to its pipe.
fn attach_cli_console() -> Vec<MutexHandle> {
    use windows::Win32::{
        Foundation::{DUPLICATE_SAME_ACCESS, DuplicateHandle},
        System::{
            Console::{
                GetConsoleMode, GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle,
            },
            Threading::GetCurrentProcess,
        },
    };
    unsafe {
        let mut redirected = Vec::new();
        for kind in [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            if let Ok(handle) = GetStdHandle(kind) {
                let mut mode = Default::default();
                if !handle.is_invalid() && GetConsoleMode(handle, &mut mode).is_err() {
                    let mut copy = HANDLE::default();
                    let process = GetCurrentProcess();
                    if DuplicateHandle(
                        process,
                        handle,
                        process,
                        &mut copy,
                        0,
                        false,
                        DUPLICATE_SAME_ACCESS,
                    )
                    .is_ok()
                    {
                        redirected.push((kind, MutexHandle(copy)));
                    }
                }
            }
        }
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        for (kind, handle) in &redirected {
            let _ = SetStdHandle(*kind, handle.0);
        }
        redirected.into_iter().map(|(_, handle)| handle).collect()
    }
}
fn is_hold_binding_active(hotkeys: &Hotkeys) -> bool {
    if !hotkeys.enabled || hotkeys.move_island.trim().is_empty() {
        return false;
    }
    let Some(b) = sirenuse_core::hotkeys::parse_binding(&hotkeys.move_island) else {
        return false;
    };
    let down = |vk: i32| unsafe { GetAsyncKeyState(vk) < 0 };
    let ctrl = down(VK_CONTROL.0 as i32);
    let alt = down(VK_MENU.0 as i32);
    let shift = down(VK_SHIFT.0 as i32);
    let win = down(VK_LWIN.0 as i32) || down(VK_RWIN.0 as i32);
    if ctrl != b.ctrl || alt != b.alt || shift != b.shift || win != b.win {
        return false;
    }
    // Never treat Alt+Tab task switching as moving the island even if Alt is bound.
    if b.alt && down(VK_TAB.0 as i32) {
        return false;
    }
    b.vk.is_none_or(|vk| down(vk as i32))
}

fn resolution_changed(
    previous: &sirenuse_core::model::Track,
    next: &sirenuse_core::model::Track,
) -> bool {
    previous.key() != next.key()
        || previous.album != next.album
        || (previous.duration_ms == 0) != (next.duration_ms == 0)
        || previous.duration_ms.abs_diff(next.duration_ms) >= 1000
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(arg) = args.first() {
        let request = match arg.as_str() {
            "--help" | "-h" => {
                println!(
                    "Sirenuse [--status | --shutdown | --toggle-controls | --settings | --fullscreen | --mini | --toggle-mini | --demo]"
                );
                return Ok(());
            }
            "--demo" => {
                return run_daemon(true);
            }
            "--settings" => {
                return sirenuse_settings::run_settings_window();
            }
            "--switch-to-mini" => return sirenuse_fullscreen::switch_to_mini(),
            "--mini" => return sirenuse_fullscreen::run_mini(),
            "--toggle-mini" => return sirenuse_fullscreen::toggle_mini(),
            "--fullscreen" => {
                return sirenuse_fullscreen::run();
            }
            "--status" => IpcRequest::Status,
            "--shutdown" => IpcRequest::Shutdown,
            "--toggle-controls" => IpcRequest::ToggleControls,
            _ => return Err(format!("Unknown option: {arg}. Use --help.").into()),
        };
        let response = if matches!(request, IpcRequest::Status) {
            let mut result = ipc::send_request(IpcRequest::Status);
            for _ in 0..2 {
                if result
                    .as_ref()
                    .is_ok_and(|r| !matches!(r, IpcResponse::Error { .. }))
                {
                    break;
                }
                std::thread::sleep(Duration::from_millis(80));
                result = ipc::send_request(IpcRequest::Status);
            }
            result?
        } else {
            ipc::send_request(request)?
        };
        match response {
            IpcResponse::Status { status } => println!("{}", serde_json::to_string(&status)?),
            IpcResponse::Error { message } => return Err(message.into()),
            IpcResponse::State { .. } | IpcResponse::Stage { .. } => {}
            IpcResponse::Ok => {}
        }
        return Ok(());
    }
    run_daemon(false)
}
fn run_daemon(demo_mode: bool) -> Result<(), Box<dyn std::error::Error>> {
    let mutex = unsafe { CreateMutexW(None, false, w!("Local\\SirenuseDaemonMutex"))? };
    let _mutex = MutexHandle(mutex);
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        for _ in 0..20 {
            if ipc::send_request(IpcRequest::ToggleControls).is_ok() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        return Err("Running instance is not responding".into());
    }
    if !demo_mode
        && let Ok(exe) = std::env::current_exe()
    {
        update::cleanup_old_executable(&exe);
    }
    let restart = daemon(demo_mode)?;
    drop(_mutex);
    if restart {
        if let Ok(exe) = std::env::current_exe() {
            let mut cmd = std::process::Command::new(exe);
            if demo_mode {
                cmd.arg("--demo");
            }
            let _ = cmd.spawn();
        }
    }
    Ok(())
}
struct MutexHandle(HANDLE);
impl Drop for MutexHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}
struct Server {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}
type Request = (IpcRequest, mpsc::SyncSender<IpcResponse>);
impl Server {
    fn new(tx: mpsc::Sender<Request>) -> io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        listener.set_nonblocking(true)?;
        let endpoint = IpcEndpoint::with_random_token(listener.local_addr()?.port());
        endpoint.save()?;
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = std::thread::spawn(move || {
            while !flag.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_write_timeout(Some(Duration::from_millis(50)));
                        let request = ipc::read_request::<IpcEnvelope>(&mut stream, &flag);
                        let response = match request {
                            Ok(env) if env.token == endpoint.token => {
                                let (reply, rx) = mpsc::sync_channel(1);
                                if tx.send((env.request, reply)).is_err() {
                                    break;
                                }
                                let deadline = Instant::now() + Duration::from_secs(2);
                                loop {
                                    match rx.recv_timeout(Duration::from_millis(50)) {
                                        Ok(response) => break response,
                                        Err(mpsc::RecvTimeoutError::Timeout)
                                            if !flag.load(Ordering::Relaxed)
                                                && Instant::now() < deadline =>
                                        {
                                            continue;
                                        }
                                        _ => {
                                            break IpcResponse::Error {
                                                message: "Daemon stopped".into(),
                                            };
                                        }
                                    }
                                }
                            }
                            _ => IpcResponse::Error {
                                message: "Invalid request or token".into(),
                            },
                        };
                        let _ = ipc::write_line(&mut stream, &response);
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        std::thread::park_timeout(Duration::from_millis(20))
                    }
                    Err(_) => break,
                }
            }
        });
        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            t.thread().unpark();
            let _ = t.join();
        }
        let _ = IpcEndpoint::remove();
    }
}
fn launch(flag: &str) {
    use std::os::windows::process::CommandExt;
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe)
            .arg(flag)
            .creation_flags(windows::Win32::System::Threading::DETACHED_PROCESS.0)
            .spawn();
    }
}
fn daemon(demo_mode: bool) -> Result<bool, Box<dyn std::error::Error>> {
    let mut settings = Settings::load(&Settings::default_path());
    let mut offsets = OffsetStore::load(OffsetStore::default_path());
    let mut island = Island::new()?;
    let (media_tx, media_rx) = mpsc::channel();
    let worker = (!demo_mode).then(|| {
        SmtcWorker::spawn(
            sirenuse_core::players::PlayerFilter::from_system(&settings.system),
            move |event| {
                let _ = media_tx.send(event);
            },
        )
    });
    let mut media_sources: Vec<MediaSourceInfo> = if demo_mode {
        vec![
            MediaSourceInfo {
                app_id: "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify".into(),
                display_name: "Spotify".into(),
                title: "Blinding Lights".into(),
                artist: "The Weeknd".into(),
                status: PlaybackStatus::Playing,
                is_browser: false,
                allowed: true,
                active: true,
                pinned: false,
            },
            MediaSourceInfo {
                app_id: "chrome.exe".into(),
                display_name: "Chrome".into(),
                title: "lofi hip hop radio".into(),
                artist: "Lofi Girl".into(),
                status: PlaybackStatus::Playing,
                is_browser: true,
                allowed: false,
                active: false,
                pinned: false,
            },
            MediaSourceInfo {
                app_id: "AppleInc.AppleMusicWin_nzyj5cx40ttqa!App".into(),
                display_name: "Apple Music".into(),
                title: "Midnight City".into(),
                artist: "M83".into(),
                status: PlaybackStatus::Paused,
                is_browser: false,
                allowed: true,
                active: false,
                pinned: false,
            },
        ]
    } else {
        Vec::new()
    };
    let mut pinned_source: Option<String> = None;
    if demo_mode {
        island.set_media_sources(media_sources.clone(), pinned_source.clone());
    }
    let mut demo_player = demo_mode.then(demo::DemoPlayer::new);
    let (tray_tx, tray_rx) = mpsc::channel();
    let tray = Tray::new(settings.behavior.mode, move |a| {
        let _ = tray_tx.send(a);
    })?;
    let (mut hotkey_status, mut failed_hotkeys) = tray.set_hotkeys(&settings.behavior.hotkeys);
    for combo in &failed_hotkeys {
        eprintln!("Hotkey unavailable: {combo}");
    }
    let (ipc_tx, ipc_rx) = mpsc::channel();
    let server = Server::new(ipc_tx)?;
    let start = Instant::now();
    let mut previous = start;
    let mut last_frame = start;
    let mut clock = PlaybackClock::new(start);
    let mut snapshot = PlaybackSnapshot::default();
    let mut art = None;
    let mut policy = SmartPolicy::default();
    let mut toggle = false;
    let mut changed = false;
    let mut track_animation_until = start;
    let mut quit = false;
    let mut paused = false;
    let mut restart = false;
    let mut placement = placement::Placement::default();
    let mut monitors = fullscreen::enumerate_monitors();
    let mut monitor_check = start;
    let mut applied = settings.clone();
    let mut render_settings = settings.clone();
    sirenuse_win::fonts::resolve_aurora(&mut render_settings);
    let mut lyrics_worker = (!demo_mode)
        .then(lyrics::LyricsWorker::new)
        .transpose()?;
    let mut updater = lyrics_worker
        .as_ref()
        .map(|lw| {
            update::UpdateWorker::new(
                lw.runtime(),
                env!("CARGO_PKG_VERSION"),
                settings.system.check_for_updates,
            )
        })
        .transpose()?;
    let mut restart_at: Option<Instant> = None;
    let mut update_restart = false;
    let mut lyric_settings = settings.clone();
    let mut fetch_lyrics = false;
    let mut refresh_lyrics = false;
    let mut import_lyrics = None;
    let mut motion_time = 0.;
    let mut bridge = bridge::Bridge::new(settings.lyrics.bridge_port);
    let mut revision = 1u64;
    let mut preview_start: Option<Instant> = None;
    let mut sample = preview_lyrics(&settings);
    let mut audio = sirenuse_win::audio::Analyzer::new();
    let mut audio_ctrl = sirenuse_win::audio::AudioController::new();

    let mut last_hover = island.hover();
    let mut output = PolicyOutput {
        state: IslandState::Hidden,
        target_opacity: 0.,
        click_through: true,
        next_timer_ms: None,
    };
    while !quit && sirenuse_island::pump_messages() {
        let now = Instant::now();
        let dt = now.duration_since(previous);
        previous = now;
        if snapshot.status == PlaybackStatus::Playing || preview_start.is_some() {
            motion_time += dt.as_secs_f32();
        }
        if settings != applied {
            revision += 1;
            if settings.lyrics.translation_language != applied.lyrics.translation_language
                || settings.typography.second_line != applied.typography.second_line
            {
                sample = preview_lyrics(&settings);
            }
            if settings.lyrics.bridge_port != applied.lyrics.bridge_port {
                bridge = bridge::Bridge::new(settings.lyrics.bridge_port);
            }
            if settings.system.check_for_updates != applied.system.check_for_updates
                && let Some(u) = updater.as_mut()
            {
                u.set_auto_check(settings.system.check_for_updates);
            }
            if let Some(w) = worker.as_ref()
                && (settings.system.player_filter_mode != applied.system.player_filter_mode
                    || settings.system.disabled_curated_players
                        != applied.system.disabled_curated_players
                    || settings.system.preferred_players != applied.system.preferred_players
                    || settings.system.ignore_browsers != applied.system.ignore_browsers)
            {
                w.set_player_filter(sirenuse_core::players::PlayerFilter::from_system(
                    &settings.system,
                ));
            }
            (hotkey_status, failed_hotkeys) = tray.set_hotkeys(&settings.behavior.hotkeys);
            for combo in &failed_hotkeys {
                eprintln!("Hotkey unavailable: {combo}");
            }
            applied = settings.clone();
            render_settings = settings.clone();
            sirenuse_win::fonts::resolve_aurora(&mut render_settings);
            island.dirty = true;
        }
        if now.duration_since(monitor_check) >= Duration::from_secs(1) {
            monitors = fullscreen::enumerate_monitors();
            monitor_check = now;
        }
        let mon = monitors
            .iter()
            .find(|m| Some(&m.name) == settings.behavior.monitor_id.as_ref())
            .or_else(|| monitors.iter().find(|m| m.is_primary))
            .ok_or("No display monitor available")?;
        let mut cursor = POINT::default();
        unsafe { let _ = GetCursorPos(&mut cursor); }
        let move_key = is_hold_binding_active(&settings.behavior.hotkeys);
        let moving = island.move_mode(move_key);
        let positioning = moving.is_some() || move_key;
        let scale = mon.dpi as f32 / 96.;
        let drawer = sirenuse_island::target(IslandState::ExpandedDrawer, &settings);
        let pill = island.pill_bounds(&settings);
        let expanded = output.state == IslandState::ExpandedDrawer && !positioning;
        let cover = output.state == IslandState::Cover;
        let current = island.current_capsule();
        let frame = if settings.behavior.floating && current.w > 0. && !positioning {
            current
        } else if cover {
            sirenuse_island::target(IslandState::Cover, &settings)
        } else if expanded { drawer } else { pill };
        // A fast drag can start and finish between two render frames.
        if let Some((start, end)) = island.released_drag() {
            placement.update(&mut settings, mon, frame, Some(start), end, scale, &mut island);
        }
        let mut origin = placement.update(&mut settings, mon, frame, moving, (cursor.x, cursor.y), scale, &mut island);
        if expanded {
            let (min_left, max_right) = if settings.behavior.floating {
                (mon.work_area.left, mon.work_area.right)
            } else {
                (mon.bounds.left, mon.bounds.right)
            };
            origin.0 = sirenuse_island::clamp_drawer_center(
                origin.0,
                island.current_capsule(),
                &settings,
                scale,
                min_left,
                max_right,
            );
        }
        island.configure(&settings, (origin.0, origin.1, 0), mon.dpi)?;
        if let Some(d) = demo_player.as_mut() {
            d.tick(dt);
            let next = d.snapshot();
            if next.track.key() != snapshot.track.key() {
                changed = true;
                track_animation_until = now + Duration::from_millis(300);
                revision += 1;
                island.dirty = true;
            }
            if next != snapshot {
                island.dirty = true;
            }
            snapshot = next;
            art = Some(d.art().to_vec());
        } else {
            for event in media_rx.try_iter() {
                match event {
                    SmtcEvent::Playback(snap) => {
                        let next = snap.unwrap_or_default();
                        let track_changed = next.track.key() != snapshot.track.key();
                        changed |= track_changed;
                        if resolution_changed(&snapshot.track, &next.track) {
                            revision += 1;
                            if let Some(lw) = lyrics_worker.as_mut() {
                                lw.fetch(
                                    next.track.clone(),
                                    settings.clone(),
                                    false,
                                    None,
                                    true,
                                );
                            }
                        }
                        if track_changed {
                            track_animation_until = now + Duration::from_millis(300);
                            art = None;
                        }
                        if next != snapshot {
                            island.dirty = true;
                        }
                        clock.update(&next, now, smtc::now_unix_ms());
                        snapshot = next;
                    }
                    SmtcEvent::Artwork { track, bytes } => {
                        if track.key() == snapshot.track.key() {
                            art = bytes;
                            revision += 1;
                            island.dirty = true;
                        }
                    }
                    SmtcEvent::Sources { sources, pinned } => {
                        media_sources = sources;
                        pinned_source = pinned;
                        island.set_media_sources(media_sources.clone(), pinned_source.clone());
                        revision += 1;
                        island.dirty = true;
                    }
                }
            }
        }
        let position = if let Some(d) = demo_player.as_ref() {
            d.position_ms()
        } else {
            bridge
                .position(&snapshot, now)
                .unwrap_or_else(|| clock.position_ms(now))
        };
        if snapshot.status == PlaybackStatus::Playing
            || preview_start.is_some_and(|at| now.duration_since(at) > Duration::from_secs(300))
        {
            preview_start = None;
        }
        let mut requests = Vec::new();
        for action in tray_rx.try_iter() {
            match action {
                TrayAction::OpenSettings => launch("--settings"),
                TrayAction::PauseDisplays => {
                    paused = !paused;
                    tray.set_paused(paused);
                    sirenuse_fullscreen::pause_players(paused);
                    island.dirty = true;
                }
                TrayAction::ToggleFullscreen => {
                    if !paused {
                        launch("--fullscreen")
                    }
                }
                TrayAction::ToggleMini => {
                    if !paused {
                        launch("--toggle-mini")
                    }
                }
                TrayAction::ToggleControls => toggle = true,
                TrayAction::ToggleMode => requests.push(IpcRequest::ToggleMode),
                TrayAction::OffsetMinus => {
                    requests.push(IpcRequest::AdjustOffset { delta_ms: -100 })
                }
                TrayAction::OffsetPlus => requests.push(IpcRequest::AdjustOffset { delta_ms: 100 }),
                TrayAction::ResetOffset => requests.push(IpcRequest::ResetOffset),
                TrayAction::Quit => quit = true,
                TrayAction::Restart => {
                    restart = true;
                    quit = true;
                }
                TrayAction::RefetchLyrics => requests.push(IpcRequest::RefetchLyrics),
            }
        }
        for action in island.actions() {
            match action {
                Action::Toggle => toggle = true,
                Action::Previous => requests.push(IpcRequest::Media {
                    command: MediaCommand::Previous,
                }),
                Action::PlayPause => requests.push(IpcRequest::Media {
                    command: MediaCommand::PlayPause,
                }),
                Action::Next => requests.push(IpcRequest::Media {
                    command: MediaCommand::Next,
                }),
                Action::Seek(f) => requests.push(IpcRequest::Media {
                    command: MediaCommand::Seek {
                        position_ms: (snapshot.track.duration_ms as f32 * f) as u64,
                    },
                }),
                Action::Offset(delta_ms) => requests.push(IpcRequest::AdjustOffset { delta_ms }),
                Action::ResetOffset => requests.push(IpcRequest::ResetOffset),
                Action::ToggleDock => {
                    let b = &mut settings.behavior;
                    b.floating = !b.floating;
                    if b.floating && b.floating_y == 0. && b.floating_x == 0.5 {
                        b.floating_y = 0.25;
                    }
                    if let Err(err) = settings.save(&Settings::default_path()) {
                        eprintln!("Could not save island position: {err}");
                    }
                    revision += 1;
                    island.dirty = true;
                }
                Action::Mode => requests.push(IpcRequest::ToggleMode),
                Action::Settings => launch("--settings"),
                Action::Fullscreen => launch("--fullscreen"),
                Action::MiniPlayer => launch("--mini"),
                Action::Audio => {
                    if island.audio_open() {
                        audio_ctrl.refresh();
                        island.set_audio_state(audio_ctrl.state().clone());
                    }
                }
                Action::SetVolume(level) => {
                    audio_ctrl.set_volume(level);
                    island.set_audio_state(audio_ctrl.state().clone());
                }
                Action::ToggleMute => {
                    audio_ctrl.toggle_mute();
                    island.set_audio_state(audio_ctrl.state().clone());
                }
                Action::SelectAudioOutput(index) => {
                    audio_ctrl.select_output(index);
                    island.set_audio_state(audio_ctrl.state().clone());
                }
                Action::Sources => {}
                Action::SelectMediaSource(index) => {
                    if let Some(src) = media_sources.get(index) {
                        requests.push(IpcRequest::SelectMediaSource {
                            app_id: Some(src.app_id.clone()),
                        });
                    }
                }
                Action::ClearPinnedSource => {
                    requests.push(IpcRequest::SelectMediaSource { app_id: None });
                }
                Action::RefetchLyrics => requests.push(IpcRequest::RefetchLyrics),
            }
        }
        let mut incoming: Vec<_> = ipc_rx.try_iter().map(|(r, tx)| (r, Some(tx))).collect();
        incoming.extend(requests.into_iter().map(|r| (r, None)));
        for (request, reply) in incoming {
            let stage = match request {
                IpcRequest::Stage { revision } => Some(revision),
                _ => None,
            };
            let mutation =
                stage.is_none() && !matches!(request, IpcRequest::Status | IpcRequest::GetState);
            let get_state = matches!(request, IpcRequest::GetState);
            let response = match request {
                IpcRequest::Preview { enabled } => {
                    if enabled && snapshot.status == PlaybackStatus::Playing {
                        IpcResponse::Error {
                            message: "Pause playback to preview the island".into(),
                        }
                    } else {
                        preview_start = enabled.then_some(now);
                        IpcResponse::Ok
                    }
                }
                IpcRequest::Status | IpcRequest::GetState | IpcRequest::Stage { .. } => {
                    let active_lyrics = demo_player
                        .as_ref()
                        .map(demo::DemoPlayer::lyrics)
                        .or_else(|| lyrics_worker.as_ref().and_then(|lw| lw.lyrics.as_ref()));
                    let status_text = if demo_player.is_some() {
                        "loaded".into()
                    } else {
                        lyrics_worker
                            .as_ref()
                            .map_or("pending", |lw| lw.status)
                            .into()
                    };
                    IpcResponse::Status {
                        status: DaemonStatus {
                            media_sources: media_sources.clone(),
                            pinned_source: pinned_source.clone(),
                            click_through: output.click_through,
                            mode: settings.behavior.mode,
                            fps_cap: settings.appearance.fps_cap,
                            duration_ms: snapshot.track.duration_ms,
                            lyrics_status: status_text,
                            lyrics_source: active_lyrics
                                .and_then(|l| l.source.as_ref())
                                .map(|s| s.provider.clone()),
                            lyrics_sync: active_lyrics
                                .map(|l| format!("{:?}", l.sync).to_lowercase())
                                .unwrap_or("none".into()),
                            lyrics_line_count: active_lyrics.map_or(0, |l| l.lines.len()),
                            active_line_text: active_lyrics.and_then(|l| {
                                l.line_index_at(effective_position(
                                    island.preview_position(snapshot.track.duration_ms, position),
                                    &offsets,
                                    &settings,
                                    &snapshot.track.key(),
                                ))
                                .map(|i| l.lines[i].text.clone())
                            }),
                            hotkey_status: hotkey_status.clone(),
                            update: updater
                                .as_ref()
                                .map(|u| u.status().clone())
                                .unwrap_or_else(|| UpdateStatus {
                                    current_version: env!("CARGO_PKG_VERSION").into(),
                                    ..Default::default()
                                }),
                            pid: std::process::id(),
                            version: env!("CARGO_PKG_VERSION").into(),
                            track: if snapshot.track.title.is_empty() {
                                None
                            } else {
                                Some(snapshot.track.clone())
                            },
                            playback: snapshot.status,
                            position_ms: position,
                            island: output.state,
                            lyrics_provider: active_lyrics
                                .and_then(|l| l.source.as_ref())
                                .map(|s| s.provider.clone()),
                            offset_ms: resolved_offset(&offsets, &settings, &snapshot.track.key()),
                        },
                    }
                }
                IpcRequest::Shutdown | IpcRequest::Quit => {
                    quit = true;
                    IpcResponse::Ok
                }
                IpcRequest::ToggleControls => {
                    toggle = true;
                    IpcResponse::Ok
                }
                IpcRequest::ToggleMode => {
                    settings.behavior.mode = if settings.behavior.mode == BehaviorMode::Classic {
                        BehaviorMode::InvertedSmart
                    } else {
                        BehaviorMode::Classic
                    };
                    match settings.save(&Settings::default_path()) {
                        Ok(()) => IpcResponse::Ok,
                        Err(e) => IpcResponse::Error {
                            message: e.to_string(),
                        },
                    }
                }
                IpcRequest::ApplySettings { settings: mut s } => {
                    s.validate();
                    settings = s;
                    IpcResponse::Ok
                }
                IpcRequest::ReloadSettings => {
                    settings = Settings::load(&Settings::default_path());
                    IpcResponse::Ok
                }
                IpcRequest::AdjustOffset { delta_ms } => {
                    let key = snapshot.track.key();
                    let current = offsets.get(&key).unwrap_or(0);
                    offsets.set(&key, current as i64 + delta_ms as i64);
                    match offsets.save() {
                        Ok(()) => IpcResponse::Ok,
                        Err(e) => IpcResponse::Error {
                            message: e.to_string(),
                        },
                    }
                }
                IpcRequest::ResetOffset => {
                    offsets.remove(&snapshot.track.key());
                    match offsets.save() {
                        Ok(()) => IpcResponse::Ok,
                        Err(e) => IpcResponse::Error {
                            message: e.to_string(),
                        },
                    }
                }
                IpcRequest::Media { command } => {
                    if let Some(d) = demo_player.as_mut() {
                        let cmd = match command {
                            MediaCommand::PlayPause => demo::DemoCommand::PlayPause,
                            MediaCommand::Play => demo::DemoCommand::Play,
                            MediaCommand::Pause => demo::DemoCommand::Pause,
                            MediaCommand::Next => demo::DemoCommand::Next,
                            MediaCommand::Previous => demo::DemoCommand::Previous,
                            MediaCommand::Seek { position_ms } => {
                                demo::DemoCommand::Seek(position_ms)
                            }
                        };
                        if d.command(cmd) {
                            changed = true;
                            track_animation_until = now + Duration::from_millis(300);
                            revision += 1;
                            art = Some(d.art().to_vec());
                        }
                        snapshot = d.snapshot();
                        island.dirty = true;
                    } else if let Some(w) = worker.as_ref() {
                        let cmd = match command {
                            MediaCommand::PlayPause => smtc::MediaCommand::PlayPause,
                            MediaCommand::Play => smtc::MediaCommand::Play,
                            MediaCommand::Pause => smtc::MediaCommand::Pause,
                            MediaCommand::Next => smtc::MediaCommand::Next,
                            MediaCommand::Previous => smtc::MediaCommand::Previous,
                            MediaCommand::Seek { position_ms } => {
                                smtc::MediaCommand::Seek(if snapshot.track.duration_ms > 0 {
                                    position_ms.min(snapshot.track.duration_ms)
                                } else {
                                    position_ms
                                })
                            }
                        };
                        w.command(cmd);
                    }
                    IpcResponse::Ok
                }
                IpcRequest::RefetchLyrics => {
                    fetch_lyrics = true;
                    refresh_lyrics = true;
                    IpcResponse::Ok
                }
                IpcRequest::SelectMediaSource { app_id } => {
                    let pin = app_id.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
                    pinned_source = pin.clone();
                    if demo_mode {
                        let chosen = pin
                            .as_deref()
                            .and_then(|p| {
                                media_sources
                                    .iter()
                                    .position(|s| s.app_id.eq_ignore_ascii_case(p))
                            })
                            .or_else(|| {
                                media_sources
                                    .iter()
                                    .position(|s| s.allowed && s.status == PlaybackStatus::Playing)
                            })
                            .or_else(|| media_sources.iter().position(|s| s.allowed));
                        for (idx, src) in media_sources.iter_mut().enumerate() {
                            src.active = chosen == Some(idx);
                            src.pinned = src.active && pin.is_some();
                        }
                        island.set_media_sources(media_sources.clone(), pinned_source.clone());
                    } else if let Some(w) = worker.as_ref() {
                        w.set_pinned_source(pin);
                    }
                    revision += 1;
                    island.dirty = true;
                    IpcResponse::Ok
                }
                IpcRequest::CheckForUpdates => match updater.as_mut() {
                    Some(u) if !demo_mode => {
                        u.check_now();
                        IpcResponse::Ok
                    }
                    _ => IpcResponse::Error {
                        message: "Update checks are unavailable in demo mode".into(),
                    },
                },
                IpcRequest::InstallUpdate => match updater.as_mut() {
                    Some(u) if !demo_mode => {
                        u.install_now();
                        IpcResponse::Ok
                    }
                    _ => IpcResponse::Error {
                        message: "Updates are unavailable in demo mode".into(),
                    },
                },
                IpcRequest::ImportLocalLyrics { path } => {
                    if snapshot.track.title.is_empty() {
                        IpcResponse::Error {
                            message: "Play a track before importing lyrics".into(),
                        }
                    } else {
                        import_lyrics = Some(path);
                        fetch_lyrics = true;
                        IpcResponse::Ok
                    }
                }
                IpcRequest::ClearTrackOffsets => {
                    offsets.clear();
                    match offsets.save() {
                        Ok(()) => IpcResponse::Ok,
                        Err(e) => IpcResponse::Error {
                            message: e.to_string(),
                        },
                    }
                }
                IpcRequest::RestartDaemon => {
                    restart = true;
                    quit = true;
                    IpcResponse::Ok
                }
                IpcRequest::PatchSettings { patch } => match patch_settings(&settings, patch) {
                    Ok(next) => {
                        settings = next;
                        match settings.save(&Settings::default_path()) {
                            Ok(()) => IpcResponse::Ok,
                            Err(e) => IpcResponse::Error {
                                message: e.to_string(),
                            },
                        }
                    }
                    Err(e) => IpcResponse::Error {
                        message: e.to_string(),
                    },
                },
                IpcRequest::ResetSettings => {
                    settings = Settings::default();
                    match settings.save(&Settings::default_path()) {
                        Ok(()) => IpcResponse::Ok,
                        Err(e) => IpcResponse::Error {
                            message: e.to_string(),
                        },
                    }
                }
            };
            island.dirty |= mutation;
            let response = if let (Some(last), IpcResponse::Status { status }) = (stage, &response)
            {
                let changed = last != revision;
                IpcResponse::Stage {
                    status: status.clone(),
                    revision,
                    lyrics: if changed {
                        demo_player
                            .as_ref()
                            .map(demo::DemoPlayer::lyrics)
                            .or_else(|| lyrics_worker.as_ref().and_then(|lw| lw.lyrics.as_ref()))
                            .cloned()
                    } else {
                        None
                    },
                    art: if changed { art.clone() } else { None },
                    settings: changed.then(|| settings.clone()),
                    lyric_position_ms: effective_position(
                        position,
                        &offsets,
                        &settings,
                        &snapshot.track.key(),
                    ),
                }
            } else if get_state {
                if let IpcResponse::Status { status } = response {
                    IpcResponse::State {
                        status,
                        settings: settings.clone(),
                        installed_fonts: Vec::new(),
                        monitors: monitors
                            .iter()
                            .map(|m| MonitorInfo {
                                id: m.id,
                                name: m.name.clone(),
                                bounds: m.bounds,
                                work_area: m.work_area,
                                dpi: m.dpi,
                                is_primary: m.is_primary,
                            })
                            .collect(),
                    }
                } else {
                    response
                }
            } else {
                response
            };
            if let Some(tx) = reply {
                let _ = tx.send(response);
            }
            tray.set_mode(settings.behavior.mode);
        }
        let screen = |c: sirenuse_island::Capsule| Rect {
            left: island.origin.0 + (c.x * scale) as i32,
            top: island.origin.1 + (c.y * scale) as i32,
            right: island.origin.0 + ((c.x + c.w) * scale) as i32,
            bottom: island.origin.1 + ((c.y + c.h) * scale) as i32,
        };
        let preview = preview_start.map(|at| now.duration_since(at).as_millis() as u64 % 12000);
        let display_status = if preview.is_some() {
            PlaybackStatus::Playing
        } else {
            snapshot.status
        };
        let fullscreen = fullscreen::detect_on_monitor(Some(mon.id));
        output = policy.step(
            &PolicyInput {
                now_ms: start.elapsed().as_millis() as u64,
                status: display_status,
                cursor: CursorSample {
                    x: cursor.x,
                    y: cursor.y,
                    left_button_down: unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } < 0,
                },
                fullscreen,
                locks: OverlayLocks {
                    dragging: positioning,
                    scrubbing: island.scrubbing(),
                    menu_open: false,
                },
                monitor_top: Some(mon.bounds.top),
                pill: screen(pill),
                drawer: screen(island.drawer_hover_bounds(&settings)),
                track_changed: changed,
                toggle,
            },
            &settings,
        );
        if preview.is_some()
            && output.state == IslandState::ThinLip
            && settings.behavior.mode == BehaviorMode::Classic
            && !screen(pill).contains(cursor.x, cursor.y)
            && fullscreen == FullscreenKind::None
        {
            output.state = IslandState::LyricsPill;
            output.click_through = true;
        }
        if positioning && output.state != IslandState::Hidden && fullscreen == FullscreenKind::None {
            output.state = if cover && settings.behavior.floating { IslandState::Cover } else { IslandState::LyricsPill };
            output.click_through = false;
            output.target_opacity = 1.;
        }
        if paused || sirenuse_fullscreen::stage_in_front() {
            output.state = IslandState::Hidden;
            output.target_opacity = 0.;
            output.click_through = true;
        }
        toggle = false;
        changed = false;
        if settings.lyrics.providers != lyric_settings.lyrics.providers
            || settings.lyrics.quality_target != lyric_settings.lyrics.quality_target
            || settings.lyrics.translation_language != lyric_settings.lyrics.translation_language
            || settings.typography.second_line != lyric_settings.typography.second_line
        {
            fetch_lyrics = true;
        }
        lyric_settings = settings.clone();
        if fetch_lyrics {
            if let Some(lw) = lyrics_worker.as_mut() {
                lw.fetch(
                    snapshot.track.clone(),
                    settings.clone(),
                    refresh_lyrics,
                    import_lyrics.take(),
                    false,
                );
            } else {
                import_lyrics = None;
            }
            fetch_lyrics = false;
            refresh_lyrics = false;
            island.dirty = true;
        }
        if lyrics_worker.as_mut().is_some_and(lyrics::LyricsWorker::poll) {
            revision += 1;
            island.dirty = true;
        }
        if updater.as_mut().is_some_and(update::UpdateWorker::poll) {
            restart_at = Some(now + Duration::from_millis(600));
        }
        if restart_at.is_some_and(|at| now >= at) {
            update_restart = true;
            restart = true;
            quit = true;
        }
        if preview.is_some() {
            island.set_lyrics(Some(&sample), "loaded", &settings);
        } else if let Some(d) = demo_player.as_ref() {
            island.set_lyrics(Some(d.lyrics()), "loaded", &settings);
        } else if let Some(lw) = lyrics_worker.as_ref() {
            island.set_lyrics(lw.lyrics.as_ref(), lw.status, &settings);
        }
        let visible = matches!(
            output.state,
            IslandState::Cover | IslandState::LyricsPill | IslandState::SongPeek | IslandState::ExpandedDrawer
        );
        let bands = if let Some(d) = demo_player.as_ref() {
            d.bands(
                visible && settings.appearance.show_waveform,
                motion_time,
            )
        } else {
            audio.update(
                visible
                    && settings.appearance.show_waveform
                    && snapshot.status == PlaybackStatus::Playing,
                settings.system.wasapi_sensitivity,
            )
        };
        island.set_indicators(bands, None, false);
        if island.audio_open() && audio_ctrl.poll() {
            island.set_audio_state(audio_ctrl.state().clone());
        }
        let animating = island.update(output, &settings, dt);
        let hover = island.hover();
        island.dirty |= hover != last_hover;
        last_hover = hover;
        let moving =
            visible && (now < track_animation_until || display_status == PlaybackStatus::Playing);
        let frame_interval = Duration::from_secs_f64(
            1. / if settings.appearance.low_power {
                15.
            } else {
                settings.appearance.fps_cap as f64
            },
        );
        if (island.dirty || moving || animating) && now.duration_since(last_frame) >= frame_interval
        {
            if let Err(e) = island.render(
                &render_settings,
                output,
                &snapshot.track,
                display_status,
                preview.unwrap_or_else(|| {
                    island.preview_position(snapshot.track.duration_ms, position)
                }),
                if preview.is_some() {
                    0
                } else {
                    resolved_offset(&offsets, &settings, &snapshot.track.key())
                },
                None,
                art.as_deref(),
                motion_time,
            ) {
                eprintln!("Island renderer will recover: {e}");
            }
            last_frame = now;
        }
        let wait = if moving || animating || island.dirty {
            frame_interval
                .saturating_sub(last_frame.elapsed())
                .as_millis()
                .max(1)
                .min(33) as u32
        } else {
            33
        };
        sirenuse_island::wait(wait);
    }
    if should_close_child_windows(restart, update_restart) {
        close_child_windows();
    }
    drop(server);
    drop(tray);
    drop(island);
    drop(worker);
    Ok(restart)
}

fn preview_lyrics(settings: &Settings) -> sirenuse_core::model::Lyrics {
    use sirenuse_core::settings::SecondLineMode;
    let mode = settings.typography.second_line;
    let mut lyrics = sirenuse_core::lrc::parse_lrc(
        "[00:00.00]<00:00.00>Let <00:00.65>the <00:01.10>music <00:01.85>play\n[00:03.00]<00:03.00>Until <00:03.85>the <00:04.40>morning\n[00:06.00]<00:06.00>Let <00:06.65>the <00:07.10>music <00:07.85>play\n[00:09.00]<00:09.00>Until <00:09.85>the <00:10.40>morning",
        12000,
    );
    let language = settings.lyrics.translation_language.as_str();
    let localized = sirenuse_core::settings::sample_translation(language);
    for (i, line) in lyrics.lines.iter_mut().enumerate() {
        let n = i % 2;
        if mode == SecondLineMode::Romanization
            || (mode == SecondLineMode::Translation && language == "en")
        {
            line.text = sirenuse_core::settings::sample_translation(
                if mode == SecondLineMode::Romanization {
                    "ja"
                } else {
                    "es"
                },
            )[n]
                .into();
            line.words.clear();
            line.romanized = Some(["Ongaku o nagashite", "Asa made"][n].into());
        }
        line.translated = Some(localized[n].into());
    }
    if mode == SecondLineMode::Romanization
        || (mode == SecondLineMode::Translation && language == "en")
    {
        lyrics.sync = sirenuse_core::model::LyricsSyncKind::Line;
    }
    lyrics
}

fn resolved_offset(
    offsets: &OffsetStore,
    settings: &Settings,
    key: &sirenuse_core::model::TrackKey,
) -> i32 {
    settings.lyrics.global_offset_ms + offsets.get(key).unwrap_or(0)
}
fn effective_position(
    pos: u64,
    offsets: &OffsetStore,
    settings: &Settings,
    key: &sirenuse_core::model::TrackKey,
) -> u64 {
    pos.saturating_add_signed(
        resolved_offset(offsets, settings, key) as i64 + sirenuse_core::clock::MINI_LEAD_MS,
    )
}
fn patch_settings(
    settings: &Settings,
    patch: serde_json::Value,
) -> Result<Settings, serde_json::Error> {
    fn merge(target: &mut serde_json::Value, patch: serde_json::Value) {
        if let (Some(target), serde_json::Value::Object(patch)) = (target.as_object_mut(), &patch) {
            for (key, value) in patch {
                merge(
                    target.entry(key.clone()).or_insert(serde_json::Value::Null),
                    value.clone(),
                );
            }
        } else {
            *target = patch;
        }
    }
    let mut value = serde_json::to_value(settings)?;
    merge(&mut value, patch);
    let mut settings: Settings = serde_json::from_value(value)?;
    settings.validate();
    Ok(settings)
}
fn should_close_child_windows(restart: bool, update_restart: bool) -> bool {
    !restart || update_restart
}

fn close_child_windows() {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, WM_CLOSE};
    use windows::core::PCWSTR;
    for (class, title) in [
        (PCWSTR::null(), w!("Sirenuse Settings")),
        (w!("Sirenuse.Fullscreen.Stage"), PCWSTR::null()),
        (w!("Sirenuse.Mini"), PCWSTR::null()),
    ] {
        // SAFETY: read-only window lookup followed by posting WM_CLOSE to our own child windows.
        unsafe {
            if let Ok(hwnd) = FindWindowW(class, title) {
                let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn child_windows_close_on_quit_and_update_restart_only() {
        assert!(should_close_child_windows(false, false));
        assert!(!should_close_child_windows(true, false));
        assert!(should_close_child_windows(true, true));
    }
    #[test]
    fn preview_has_timed_words_and_localized_second_lines() {
        let mut s = Settings::default();
        s.typography.second_line = sirenuse_core::settings::SecondLineMode::Translation;
        assert_eq!(preview_lyrics(&s).lines[0].text, "Que suene la música");
        s.lyrics.translation_language = "vi".into();
        let demo = preview_lyrics(&s);
        assert_eq!(demo.lines.len(), 4);
        assert_eq!(demo.lines[0].words.len(), 4);
        assert_eq!(
            demo.lines[0].translated.as_deref(),
            Some(sirenuse_core::settings::sample_translation("vi")[0])
        );
        assert_eq!(demo.line_index_at(11999), Some(3));
    }

    #[test]
    fn offsets_add_to_global_and_apply_while_paused() {
        let path =
            std::env::temp_dir().join(format!("sirenuse-offset-test-{}.json", std::process::id()));
        let mut offsets = OffsetStore::load(path);
        offsets.clear();
        let key = sirenuse_core::model::TrackKey::new("artist", "song");
        let mut settings = Settings::default();
        settings.lyrics.global_offset_ms = 200;
        assert_eq!(effective_position(1000, &offsets, &settings, &key), 1240);
        offsets.set(&key, -100);
        assert_eq!(effective_position(1000, &offsets, &settings, &key), 1140);
        offsets.remove(&key);
        assert_eq!(effective_position(1000, &offsets, &settings, &key), 1240);
        offsets.set(&key, 100);
        offsets.clear();
        assert_eq!(offsets.get(&key), None);
    }
    #[test]
    fn partial_settings_patch_preserves_other_fields_and_validates() {
        let next = patch_settings(
            &Settings::default(),
            serde_json::json!({"typography":{"font_size":999}}),
        )
        .unwrap();
        assert_eq!(next.typography.font_size, 72.);
        assert_eq!(next.lyrics, Settings::default().lyrics);
        assert!(
            patch_settings(&next, serde_json::json!({"typography":{"font_size":"bad"}})).is_err()
        );
    }
}

#[cfg(test)]
mod resolution_tests {
    use super::*;
    #[test]
    fn recording_metadata_restarts_pending_resolution() {
        let original = sirenuse_core::model::Track {
            title: "Song".into(),
            artist: "Artist".into(),
            ..Default::default()
        };
        let mut next = original.clone();
        next.duration_ms = 180000;
        assert!(resolution_changed(&original, &next));
        let mut album = next.clone();
        album.album = "Live recording".into();
        assert!(resolution_changed(&next, &album));
        album.duration_ms += 20;
        assert!(!resolution_changed(&album, &{
            let mut t = album.clone();
            t.duration_ms += 20;
            t
        }));
    }
}
