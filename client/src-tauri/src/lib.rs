//! KONİ istemcisi: Tauri kabuğu + kokpit video yüzeyi + libmpv.
//!
//! Faz 0 spike. Video, ana pencerenin altında native bir child pencerede
//! (Windows'ta HWND) mpv tarafından çizilir; web UI sağ kolon ve alt bardadır.

#[macro_use]
mod i18n;
mod account;
mod adblock;
mod addons;
mod cast;
mod commands;
mod debrid;
mod download;
mod library;
mod lobby;
mod lounge;
mod media;
mod page;
mod sniffer;
mod sport;
mod spotify;
mod sync;
mod tracks;
mod update;
mod watchdog;
mod waveform;

use std::sync::{Arc, Mutex};

use koni_player::{Player, PlayerOptions};
use koni_surface::LayoutConfig;
use tauri::Manager;

/// Platforma göre video yüzeyi: Windows'ta child HWND, macOS'ta OpenGL görünümü.
#[cfg(windows)]
pub type Surface = koni_surface::Win32ChildSurface;
#[cfg(target_os = "macos")]
pub type Surface = koni_surface::MacVideoSurface;
#[cfg(not(any(windows, target_os = "macos")))]
pub type Surface = NoSurface;

/// Gömülü video yüzeyi olmayan platformlar için yer tutucu.
#[cfg(not(any(windows, target_os = "macos")))]
pub struct NoSurface;

#[derive(Default)]
pub struct AppState {
    /// libmpv yüklenemezse `None`; komutlar anlaşılır bir hata döner.
    pub player: Mutex<Option<Arc<Player>>>,
    pub player_error: Mutex<Option<String>>,
    /// Yalnızca ana (UI) thread'den dokunulur: `run_on_main_thread` ile.
    pub surface: Mutex<Option<Surface>>,
    pub layout: Mutex<LayoutConfig>,
    /// Açık oda oturumu (yoksa oynatıcı yerel kontrol edilir).
    pub sync: Mutex<Option<sync::SyncHandle>>,
    /// Açık Sanal Yakalayıcının sayfası; yakalanınca ya da pencere kapanınca boşalır.
    pub sniff_page: Mutex<Option<String>>,
    /// Keşfet modunda tarayıcının oturacağı alan (`sniffer::set_embed`).
    pub sniff_rect: Mutex<Option<sniffer::EmbedRect>>,
    /// Açık yakalayıcı video alanına gömülü mü (çerçevesiz).
    pub sniff_embedded: Mutex<bool>,
}

pub fn run() {
    let builder = tauri::Builder::default();
    // Tek örnek: ikinci açılış (davet linkine tıklama) mevcut pencereyi öne getirir;
    // deep-link özelliği linki ilk örneğe iletir. Diğer eklentilerden önce kurulmalı.
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.unminimize();
            let _ = w.show();
            let _ = w.set_focus();
        }
    }));
    builder
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(AppState::default())
        .setup(|app| {
            // Geliştirme modunda (dev.ps1) kurulum yok: koni:// şemasını bu exe'ye kaydet.
            #[cfg(all(debug_assertions, any(windows, target_os = "linux")))]
            {
                use tauri_plugin_deep_link::DeepLinkExt;
                if let Err(e) = app.deep_link().register_all() {
                    eprintln!("[koni] koni:// kaydedilemedi: {e}");
                }
            }
            let window = app.get_webview_window("main").ok_or(crate::i18n::trs(
                "ana pencere bulunamadı",
                "main window not found",
            ))?;
            let handle = app.handle().clone();
            window.on_window_event(move |e| {
                if matches!(
                    e,
                    tauri::WindowEvent::Moved(_) | tauri::WindowEvent::Resized(_)
                ) {
                    sniffer::place(&handle);
                }
                // macOS: görünüm kenar boşluklarını kendisi korur; çizim boyutu burada güncellenir.
                #[cfg(target_os = "macos")]
                if matches!(e, tauri::WindowEvent::Resized(_)) {
                    use koni_surface::VideoSurface;
                    let state = handle.state::<AppState>();
                    if let Ok(mut s) = state.surface.try_lock() {
                        if let Some(s) = s.as_mut() {
                            s.on_parent_resized(0, 0, 1.0);
                        }
                    };
                }
            });
            let state = app.state::<AppState>();
            let wid = init_surface(&window, &state);
            init_player(app.handle(), &state, wid);
            #[cfg(target_os = "macos")]
            attach_player(&state);
            if let Ok(dir) = app.path().app_data_dir() {
                media::spawn_ytdlp_update(dir);
            }
            if let Ok(dir) = app.path().app_log_dir() {
                cast::set_log_dir(dir);
            }
            watchdog::spawn(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::player_load,
            commands::player_play,
            commands::player_pause,
            commands::player_toggle_pause,
            commands::player_seek,
            commands::player_set_speed,
            commands::player_screenshot,
            commands::player_set_volume,
            commands::player_add_subtitle,
            commands::player_sub_delay,
            commands::player_sub_pick,
            commands::player_sub_restore,
            commands::player_tracks,
            commands::player_music_view,
            commands::player_cover,
            commands::player_set_track,
            commands::player_set_lang_prefs,
            commands::player_state,
            commands::set_layout,
            commands::set_fullscreen,
            commands::open_cast_panel,
            commands::cast_devices,
            commands::cast_prepare,
            commands::cast_play,
            commands::cast_control,
            commands::cast_position,
            commands::cast_back,
            commands::sync_connect,
            commands::sync_play,
            commands::sync_pause,
            commands::sync_seek,
            commands::sync_toggle,
            commands::sync_seek_by,
            commands::sync_close,
            commands::sync_reopen,
            commands::sync_leave,
            commands::sync_continue_without,
            commands::sync_set_cohost,
            commands::sync_set_policy,
            commands::sync_set_view,
            commands::sync_break,
            commands::sync_ready,
            commands::web_search,
            commands::media_list,
            commands::sync_resync,
            commands::sync_download,
            commands::offline_download,
            commands::offline_cancel,
            commands::offline_list,
            commands::offline_delete,
            commands::account_get,
            commands::account_login,
            commands::account_register,
            commands::account_logout,
            commands::stats_get,
            commands::feed_get,
            commands::watch_report,
            commands::lists_call,
            commands::detail_get,
            commands::solo_night,
            commands::solo_night_pick,
            commands::browse_get,
            commands::skip_get,
            commands::skip_set,
            commands::upcoming_get,
            commands::recs_get,
            commands::event_op,
            commands::recap_get,
            commands::recap_save_png,
            commands::friends,
            commands::profile,
            commands::admin,
            commands::avatar_get,
            commands::lobby_start,
            commands::lobby_decline,
            commands::lobby_remote_state,
            commands::bug_report,
            commands::sync_fun,
            commands::queue_add,
            commands::media_waveform,
            commands::media_prefetch,
            commands::subs_hash,
            commands::subs_search_episode,
            commands::subs_apply_url,
            commands::player_add_subtitle_text,
            commands::sniffer_close,
            commands::browse_open,
            commands::browse_embed,
            commands::browse_nav,
            commands::browse_state,
            commands::sync_page,
            commands::page_video,
            commands::debrid_status,
            commands::debrid_set_key,
            commands::debrid_clear_key,
            commands::set_relay,
            commands::addons_list,
            commands::addon_add,
            commands::addon_remove,
            commands::catalog_search,
            commands::library_get,
            commands::library_add,
            commands::library_remove,
            commands::library_scan,
            commands::catalog_popular,
            commands::catalog_episodes,
            commands::addon_streams,
            commands::debrid_open,
            commands::sport_catalogs,
            commands::sport_catalog,
            commands::sport_match,
            commands::sport_open,
            commands::sport_chapters,
            commands::debrid_check,
            commands::set_lang,
            update::update_check,
            update::update_install,
        ])
        .run(tauri::generate_context!())
        .expect("KONİ başlatılamadı");
}

/// Video yüzeyini oluşturur; Windows'ta mpv'ye verilecek `wid`'i döner (macOS'ta
/// `None`: mpv render API ile çizer). `setup` ana thread'de çalışır, doğru yer.
#[cfg(any(windows, target_os = "macos"))]
fn init_surface(window: &tauri::WebviewWindow, state: &AppState) -> Option<i64> {
    use koni_surface::{MpvTarget, VideoSurface};
    use raw_window_handle::HasWindowHandle;

    let layout = state.layout.lock().unwrap().clone();
    let handle = match window.window_handle() {
        Ok(h) => h.as_raw(),
        Err(e) => {
            eprintln!("[koni] pencere handle alınamadı: {e}");
            return None;
        }
    };
    // macOS: wry pencerenin içerik görünümünü değiştirir; yüzey NSWindow üzerinden yerleşir.
    #[cfg(target_os = "macos")]
    let created = {
        let _ = handle;
        match window.ns_window() {
            // SAFETY: Tauri'nin canlı NSWindow'u, ana thread'de.
            Ok(w) => unsafe { Surface::create_in_window(w, &layout) },
            Err(e) => Err(koni_surface::SurfaceError::UnsupportedHandle(e.to_string())),
        }
    };
    #[cfg(windows)]
    let created = Surface::create(handle, &layout);
    match created {
        Ok(mut surface) => {
            if let (Ok(size), Ok(scale)) = (window.inner_size(), window.scale_factor()) {
                surface.on_parent_resized(size.width as i32, size.height as i32, scale);
            }
            let wid = match surface.mpv_target() {
                MpvTarget::Wid(wid) => Some(wid),
                MpvTarget::RenderApi => None,
            };
            *state.surface.lock().unwrap() = Some(surface);
            wid
        }
        Err(e) => {
            eprintln!("[koni] video yüzeyi oluşturulamadı: {e}");
            None
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn init_surface(_window: &tauri::WebviewWindow, _state: &AppState) -> Option<i64> {
    eprintln!("[koni] bu platformda gömülü video yüzeyi yok; mpv kendi penceresini açar");
    None
}

fn init_player(app: &tauri::AppHandle, state: &AppState, wid: Option<i64>) {
    // macOS: yüzey varsa kareleri render API ile kendimiz çizeriz.
    let render_api = cfg!(target_os = "macos") && state.surface.lock().unwrap().is_some();
    let opts = PlayerOptions {
        wid,
        lib_path: libmpv_next_to_exe(),
        extra_options: if render_api {
            vec![("vo".into(), "libmpv".into())]
        } else {
            Vec::new()
        },
    };
    match Player::new(opts) {
        Ok(player) => {
            let player = Arc::new(player);
            spawn_event_pump(app.clone(), player.clone());
            *state.player.lock().unwrap() = Some(player);
        }
        Err(e) => {
            let msg = tr!("libmpv yüklenemedi: {e}", "couldn't load libmpv: {e}");
            eprintln!("[koni] {msg}");
            *state.player_error.lock().unwrap() = Some(msg);
        }
    }
}

/// macOS: player hazırsa yüzeye bağla; olmazsa video yok ama uygulama açılır.
#[cfg(target_os = "macos")]
fn attach_player(state: &AppState) {
    let Some(player) = state.player.lock().unwrap().clone() else {
        return;
    };
    if let Some(surface) = state.surface.lock().unwrap().as_mut() {
        match surface.attach_player(player) {
            Ok(()) => eprintln!("[koni] OpenGL: {:?}", koni_surface::gl_vendor()),
            Err(e) => {
                let msg = tr!(
                    "video yüzeyi bağlanamadı: {e}",
                    "couldn't attach the video surface: {e}"
                );
                eprintln!("[koni] {msg}");
                *state.player_error.lock().unwrap() = Some(msg);
            }
        }
    }
}

/// Paketlenmiş libmpv varsa onu kullan (LGPL: kullanıcı değiştirebilir): Windows'ta
/// exe'nin yanında, macOS'ta `KONI.app/Contents/Frameworks` içinde.
pub(crate) fn libmpv_next_to_exe() -> Option<std::path::PathBuf> {
    let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    #[cfg(target_os = "macos")]
    let (dir, names) = (
        dir.join("../Frameworks"),
        ["libmpv.2.dylib", "libmpv.dylib"],
    );
    #[cfg(not(target_os = "macos"))]
    let names = ["libmpv-2.dll", "mpv-2.dll"];
    names.iter().map(|n| dir.join(n)).find(|p| p.exists())
}

/// mpv olay kuyruğunu boşaltır (`wait_event` tek thread'den çağrılmalı).
/// Odadayken yeni yüklenen dosya oda konumuna hizalanır.
fn spawn_event_pump(app: tauri::AppHandle, player: Arc<Player>) {
    std::thread::Builder::new()
        .name("mpv-events".into())
        .spawn(move || loop {
            match player.wait_event(1.0) {
                Some(koni_player::PlayerEvent::Shutdown) => break,
                Some(koni_player::PlayerEvent::FileLoaded) => {
                    eprintln!("[koni] dosya yüklendi");
                    // Yeni dosya açıldı: TV'deki eski video kapanır.
                    if cast::linked().is_some() {
                        cast::send(cast::Control::Stop);
                        cast::link(None);
                    }
                    tracks::on_file_loaded(&player);
                    let music = lounge::on_file_loaded(&player);
                    let state = app.state::<AppState>();
                    let tx = state.sync.lock().unwrap().as_ref().map(|h| h.tx.clone());
                    if let Some(tx) = tx {
                        let _ = tx.send(sync::UiCmd::Music(music));
                        let _ = tx.send(sync::UiCmd::Realign);
                    }
                }
                Some(koni_player::PlayerEvent::EndFile) => eprintln!("[koni] dosya bitti"),
                _ => {}
            }
        })
        .expect("mpv olay thread'i başlatılamadı");
}

#[cfg(test)]
mod acl_tests {
    /// Kayıtlı her komut build.rs listesinde ve default.json'da olmalı; yoksa
    /// arayüzden çağrı "not allowed by ACL" ile sessizce düşer.
    #[test]
    fn every_command_is_allowed() {
        let lib = include_str!("lib.rs");
        let build = include_str!("../build.rs");
        let caps = include_str!("../capabilities/default.json");
        let mut n = 0;
        for part in lib.split("commands::").skip(1) {
            let name: String = part
                .chars()
                .take_while(|c| c.is_ascii_lowercase() || *c == '_')
                .collect();
            if name.is_empty() || name == "page_video" {
                continue;
            }
            n += 1;
            assert!(build.contains(&format!("\"{name}\"")), "build.rs: {name}");
            let perm = format!("\"allow-{}\"", name.replace('_', "-"));
            assert!(caps.contains(&perm), "default.json: {perm}");
        }
        assert!(n > 10);
    }
}
