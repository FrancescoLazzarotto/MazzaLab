//! mazzalab-desktop entry point
//!
//! The desktop app runs a full show server in-process (engine, audio, OSC
//! and the web API, reachable by tablets on the network) and shows the
//! operator UI in a native window pointed at that server. The File menu
//! creates, opens and saves shows; another show opens inside the running
//! server, so tablets stay connected and the ports stay the same. The Video
//! menu puts the show's stages full screen on the displays they name. The
//! Server menu makes the machine the hot backup of another, or takes over.
//!
//! Usage: `mazzalab-desktop [show.mazzalab]`. Without a path the show is
//! `Documents/MazzaLab/Untitled.mazzalab`.

// Release builds on Windows should not open a console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod recent;
mod screens;

use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use mazzalab_core::Workspace;
use mazzalab_server::{
    AudioBackend, Completion, LightingBackend, LogOutput, LtcBackend, MidiBackend, NetworkBackend,
    Output, RunningServer, ScreensHandle, ServerConfig, StageBackend,
};
use recent::Recents;
use screens::{DesktopScreens, MENU_SCREENS, StageScreens};
use tauri::menu::{CheckMenuItemBuilder, Menu, MenuBuilder, MenuItemBuilder, SubmenuBuilder};
use tauri::{
    App, AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent, Wry,
};
use tauri_plugin_dialog::{
    DialogExt, FileDialogBuilder, FilePath, MessageDialogButtons, MessageDialogKind,
    MessageDialogResult,
};
use tokio::sync::{Mutex, oneshot};
use tracing_subscriber::EnvFilter;

const MAIN_WINDOW: &str = "main";

const MENU_NEW: &str = "new";
const MENU_OPEN: &str = "open";
const MENU_SAVE: &str = "save";
const MENU_SAVE_AS: &str = "save_as";
const MENU_QUIT: &str = "quit";
const MENU_BACKUP: &str = "backup";
const MENU_TAKE_OVER: &str = "take_over";
const MENU_RECENT_CLEAR: &str = "recent_clear";
/// Ids of the recent shows in the menu are this and their place in the list.
const MENU_RECENT: &str = "recent:";

const BACKUP_WINDOW: &str = "backup";

/// App-wide state.
struct Desktop {
    lang: Lang,
    /// The shows opened lately, and the file that keeps them.
    recents: std::sync::Mutex<Recents>,
    recents_file: Option<PathBuf>,
    /// The show being run. File actions hold the lock from start to finish,
    /// so a second action started meanwhile (e.g. a double-clicked menu) is
    /// ignored instead of interleaving dialogs.
    session: Mutex<Option<Session>>,
    /// Set once closing has been confirmed, so the close goes through.
    closing: AtomicBool,
}

/// The server running the show. Which show it is, the server knows: a
/// browser on the network may open another one.
struct Session {
    server: RunningServer,
}

impl Session {
    fn show(&self) -> Option<PathBuf> {
        self.server.handle.path().map(|path| path.to_path_buf())
    }

    fn name(&self) -> String {
        self.show()
            .map_or_else(|| "Untitled".to_owned(), |show| show_name(&show))
    }

    fn url(&self) -> String {
        format!("http://127.0.0.1:{}/", self.server.http.port())
    }

    fn title(&self) -> String {
        title(self.show().as_deref())
    }
}

fn title(show: Option<&Path>) -> String {
    match show {
        Some(show) => format!("MazzaLab — {}", show.display()),
        None => "MazzaLab".to_owned(),
    }
}

/// Language of the native menus and dialogs, from the system locale (the web
/// UI picks its own the same way).
#[derive(Debug, Clone, Copy)]
enum Lang {
    En,
    It,
}

impl Lang {
    fn detect() -> Self {
        match sys_locale::get_locale() {
            Some(locale) if locale.to_lowercase().starts_with("it") => Self::It,
            _ => Self::En,
        }
    }

    fn t(self, en: &'static str, it: &'static str) -> &'static str {
        match self {
            Self::En => en,
            Self::It => it,
        }
    }
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(setup)
        .on_menu_event(|app, event| {
            let app = app.clone();
            match event.id().as_ref() {
                MENU_NEW => spawn(new_show(app)),
                MENU_OPEN => spawn(open_show(app)),
                MENU_SAVE => spawn(save_show(app)),
                MENU_SAVE_AS => spawn(save_show_as(app)),
                MENU_SCREENS => app.state::<Arc<DesktopScreens>>().toggle(),
                MENU_BACKUP => backup_window(&app),
                MENU_TAKE_OVER => spawn(take_over(app)),
                MENU_RECENT_CLEAR => forget_recents(&app),
                id if id.starts_with(MENU_RECENT) => {
                    if let Ok(index) = id[MENU_RECENT.len()..].parse() {
                        spawn(open_recent(app, index));
                    }
                }
                MENU_QUIT => {
                    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
                        let _ = window.close();
                    }
                }
                _ => {}
            }
        })
        .on_window_event(|window, event| {
            // Stage windows just close; the main window asks first.
            if window.label() != MAIN_WINDOW {
                return;
            }
            if let WindowEvent::CloseRequested { api, .. } = event {
                let app = window.app_handle().clone();
                if !app.state::<Desktop>().closing.load(Ordering::SeqCst) {
                    api.prevent_close();
                    spawn(close(app));
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("MazzaLab failed to start");
}

fn setup(app: &mut App) -> Result<(), Box<dyn Error>> {
    let lang = Lang::detect();
    let ui_dir = ui_dir(app);
    let show = initial_show(app)?;
    // A fault leaves a report beside the show, to be read and sent by hand.
    if let Some(folder) = show.parent() {
        mazzalab_server::crash::install(folder.join("crashes"));
    }
    let (workspace, recovered) = mazzalab_server::read_show(&show)?;
    let screens = DesktopScreens::new(app.handle().clone());
    app.manage(Arc::clone(&screens));
    let server = tauri::async_runtime::block_on(start_server(
        &show, workspace, recovered, ui_dir, &screens,
    ))?;
    tracing::info!(show = %show.display(), osc = %server.osc_udp, http = %server.http, "show server running");
    let session = Session { server };
    follow_title(app.handle().clone(), &session);

    let recents_file = app
        .path()
        .app_config_dir()
        .ok()
        .map(|folder| folder.join("recent-shows.json"));
    let mut recents = recents_file
        .as_deref()
        .map(Recents::load)
        .unwrap_or_default();
    if recents.add(&show)
        && let Some(file) = &recents_file
    {
        recents.save(file);
    }
    app.set_menu(menu(app.handle(), lang, recents.shows())?)?;
    let builder = WebviewWindowBuilder::new(
        app,
        MAIN_WINDOW,
        WebviewUrl::External(session.url().parse()?),
    )
    .title(session.title())
    .inner_size(1440.0, 900.0)
    .min_inner_size(900.0, 600.0)
    // The UI reorders cues and imports files with the browser's own drag
    // and drop, which the native handler would otherwise swallow.
    .disable_drag_drop_handler();
    // Every webview of the app must be started with the same arguments.
    #[cfg(windows)]
    let builder = builder.additional_browser_args(screens::BROWSER_ARGS);
    builder.build()?;
    screens.set_base(Some(session.url()));
    app.manage(Desktop {
        lang,
        recents: std::sync::Mutex::new(recents),
        recents_file,
        session: Mutex::new(Some(session)),
        closing: AtomicBool::new(false),
    });
    Ok(())
}

fn spawn(task: impl Future<Output = ()> + Send + 'static) {
    tauri::async_runtime::spawn(task);
}

fn menu(app: &AppHandle, lang: Lang, recents: &[PathBuf]) -> tauri::Result<Menu<Wry>> {
    let item = |id: &str, text: &str, accelerator: &str| {
        MenuItemBuilder::with_id(id, text)
            .accelerator(accelerator)
            .build(app)
    };
    let quit = item(
        MENU_QUIT,
        lang.t("Quit MazzaLab", "Esci da MazzaLab"),
        "CmdOrCtrl+Q",
    )?;

    let video = SubmenuBuilder::new(app, lang.t("Video", "Video"))
        .item(
            &CheckMenuItemBuilder::with_id(
                MENU_SCREENS,
                lang.t("Show Stages on Screens", "Mostra gli stage sugli schermi"),
            )
            .accelerator("CmdOrCtrl+Shift+D")
            .build(app)?,
        )
        .build()?;

    let server = SubmenuBuilder::new(app, lang.t("Server", "Server"))
        .item(&item(
            MENU_BACKUP,
            lang.t(
                "Follow Another Server as Backup…",
                "Segui un altro server come backup…",
            ),
            "CmdOrCtrl+Shift+B",
        )?)
        .item(
            &MenuItemBuilder::with_id(
                MENU_TAKE_OVER,
                lang.t(
                    "Take Over from the Main Server",
                    "Subentra al server principale",
                ),
            )
            .build(app)?,
        )
        .build()?;

    let mut recent = SubmenuBuilder::new(app, lang.t("Open Recent", "Apri recenti"));
    for (index, show) in recents.iter().enumerate() {
        let folder = show
            .parent()
            .map(|folder| format!(" — {}", folder.display()))
            .unwrap_or_default();
        recent = recent.item(
            &MenuItemBuilder::with_id(
                format!("{MENU_RECENT}{index}"),
                format!("{}{folder}", show_name(show)),
            )
            .build(app)?,
        );
    }
    if recents.is_empty() {
        recent = recent.item(
            &MenuItemBuilder::new(lang.t("No Recent Shows", "Nessuno show recente"))
                .enabled(false)
                .build(app)?,
        );
    }
    let recent = recent
        .separator()
        .item(
            &MenuItemBuilder::with_id(MENU_RECENT_CLEAR, lang.t("Clear Menu", "Svuota il menu"))
                .enabled(!recents.is_empty())
                .build(app)?,
        )
        .build()?;

    let file = SubmenuBuilder::new(app, lang.t("File", "File"))
        .item(&item(
            MENU_NEW,
            lang.t("New Show…", "Nuovo show…"),
            "CmdOrCtrl+N",
        )?)
        .item(&item(MENU_OPEN, lang.t("Open…", "Apri…"), "CmdOrCtrl+O")?)
        .item(&recent)
        .separator()
        .item(&item(MENU_SAVE, lang.t("Save", "Salva"), "CmdOrCtrl+S")?)
        .item(&item(
            MENU_SAVE_AS,
            lang.t("Save As…", "Salva con nome…"),
            "CmdOrCtrl+Shift+S",
        )?);

    // On macOS Quit lives in the application menu, and text fields only get
    // the clipboard shortcuts through an Edit menu. Undo and redo are left
    // out: the web UI handles them for the show itself.
    #[cfg(target_os = "macos")]
    {
        use tauri::menu::PredefinedMenuItem;
        let application = SubmenuBuilder::new(app, "MazzaLab")
            .about(None)
            .separator()
            .services()
            .separator()
            .hide()
            .hide_others()
            .show_all()
            .separator()
            .item(&quit)
            .build()?;
        let edit = SubmenuBuilder::new(app, lang.t("Edit", "Modifica"))
            .cut()
            .copy()
            .paste()
            .item(&PredefinedMenuItem::select_all(app, None)?)
            .build()?;
        MenuBuilder::new(app)
            .items(&[&application, &file.build()?, &edit, &video, &server])
            .build()
    }
    #[cfg(not(target_os = "macos"))]
    {
        let file = file.separator().item(&quit).build()?;
        MenuBuilder::new(app)
            .items(&[&file, &video, &server])
            .build()
    }
}

/// Server > Follow Another Server as Backup: the server's own page for it,
/// in a small window.
fn backup_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(BACKUP_WINDOW) {
        let _ = window.set_focus();
        return;
    }
    let Some(url) = backup_url(app) else {
        return;
    };
    let builder = WebviewWindowBuilder::new(app, BACKUP_WINDOW, WebviewUrl::External(url))
        .title("MazzaLab · Backup")
        .inner_size(520.0, 470.0)
        .min_inner_size(420.0, 400.0);
    // Every webview of the app must be started with the same arguments.
    #[cfg(windows)]
    let builder = builder.additional_browser_args(screens::BROWSER_ARGS);
    if let Err(error) = builder.build() {
        tracing::warn!(%error, "backup window not opened");
    }
}

fn backup_url(app: &AppHandle) -> Option<tauri::Url> {
    let desktop = app.state::<Desktop>();
    let session = desktop.session.try_lock().ok()?;
    let url = format!("{}backup", session.as_ref()?.url());
    url.parse().ok()
}

/// Server > Take Over: stops following and runs the show here.
async fn take_over(app: AppHandle) {
    let desktop = app.state::<Desktop>();
    let handle = {
        let Ok(session) = desktop.session.try_lock() else {
            return;
        };
        session
            .as_ref()
            .map(|session| session.server.handle.clone())
    };
    if let Some(handle) = handle {
        handle.stop_following().await;
    }
}

/// File > New: asks where to create the show, then opens it empty.
async fn new_show(app: AppHandle) {
    let desktop = app.state::<Desktop>();
    let Ok(mut session) = desktop.session.try_lock() else {
        return;
    };
    let lang = desktop.lang;
    if !confirm_discard(&app, session.as_ref(), lang).await {
        return;
    }
    let dialog = show_dialog(&app, lang)
        .set_title(lang.t("New Show", "Nuovo show"))
        .set_file_name(format!("Untitled.{}", mazzalab_project::FILE_EXTENSION));
    let Some(path) = pick(dialog, Pick::Save).await else {
        return;
    };
    let workspace = Workspace::new(show_name(&path));
    if let Err(error) = mazzalab_project::save(&path, &workspace) {
        return report(
            &app,
            lang.t(
                "The show could not be created.",
                "Impossibile creare lo show.",
            ),
            &error.to_string(),
        );
    }
    switch_to(&app, &mut session, path, workspace, false).await;
}

/// File > Open.
async fn open_show(app: AppHandle) {
    let desktop = app.state::<Desktop>();
    let Ok(mut session) = desktop.session.try_lock() else {
        return;
    };
    let lang = desktop.lang;
    if !confirm_discard(&app, session.as_ref(), lang).await {
        return;
    }
    let dialog = show_dialog(&app, lang).set_title(lang.t("Open Show", "Apri show"));
    let Some(path) = pick(dialog, Pick::Open).await else {
        return;
    };
    match mazzalab_server::read_show(&path) {
        Ok((workspace, recovered)) => {
            switch_to(&app, &mut session, path, workspace, recovered).await;
        }
        Err(error) => report(
            &app,
            lang.t(
                "The show could not be opened.",
                "Impossibile aprire lo show.",
            ),
            &error,
        ),
    }
}

/// File > Open Recent > a show.
async fn open_recent(app: AppHandle, index: usize) {
    let desktop = app.state::<Desktop>();
    let Ok(mut session) = desktop.session.try_lock() else {
        return;
    };
    let lang = desktop.lang;
    let Some(path) = lock(&desktop.recents).get(index).map(Path::to_path_buf) else {
        return;
    };
    if !confirm_discard(&app, session.as_ref(), lang).await {
        return;
    }
    match mazzalab_server::read_show(&path) {
        Ok((workspace, recovered)) => {
            switch_to(&app, &mut session, path, workspace, recovered).await;
        }
        Err(error) => {
            // A show that is gone or unreadable is not offered again.
            forget(&app, Some(&path));
            report(
                &app,
                lang.t(
                    "The show could not be opened.",
                    "Impossibile aprire lo show.",
                ),
                &error,
            );
        }
    }
}

fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Puts a show first in File > Open Recent.
fn remember(app: &AppHandle, show: &Path) {
    let Some(desktop) = app.try_state::<Desktop>() else {
        return;
    };
    let changed = lock(&desktop.recents).add(show);
    if changed {
        store_recents(app, &desktop);
    }
}

/// Takes a show off File > Open Recent, or all of them.
fn forget(app: &AppHandle, show: Option<&Path>) {
    let Some(desktop) = app.try_state::<Desktop>() else {
        return;
    };
    match show {
        Some(show) => lock(&desktop.recents).forget(show),
        None => lock(&desktop.recents).clear(),
    }
    store_recents(app, &desktop);
}

fn forget_recents(app: &AppHandle) {
    forget(app, None);
}

/// Writes the list down and shows it in the menu.
fn store_recents(app: &AppHandle, desktop: &Desktop) {
    let recents = lock(&desktop.recents).clone();
    if let Some(file) = &desktop.recents_file {
        recents.save(file);
    }
    if let Ok(menu) = menu(app, desktop.lang, recents.shows()) {
        let _ = app.set_menu(menu);
    }
}

/// File > Save.
async fn save_show(app: AppHandle) {
    let desktop = app.state::<Desktop>();
    let Ok(session) = desktop.session.try_lock() else {
        return;
    };
    if let Some(session) = session.as_ref()
        && let Err(error) = session.server.handle.save().await
    {
        report(
            &app,
            desktop.lang.t(
                "The show could not be saved.",
                "Impossibile salvare lo show.",
            ),
            &error,
        );
    }
}

/// File > Save As: writes the show to a new file, which then becomes the
/// open show. The original file keeps its last saved state.
async fn save_show_as(app: AppHandle) {
    let desktop = app.state::<Desktop>();
    let Ok(session) = desktop.session.try_lock() else {
        return;
    };
    let lang = desktop.lang;
    let Some(current) = session.as_ref() else {
        return;
    };
    let mut dialog = show_dialog(&app, lang)
        .set_title(lang.t("Save Show As", "Salva show con nome"))
        .set_file_name(format!(
            "{}.{}",
            current.name(),
            mazzalab_project::FILE_EXTENSION
        ));
    if let Some(folder) = current
        .show()
        .and_then(|show| show.parent().map(Path::to_path_buf))
        .filter(|folder| folder.is_dir())
    {
        dialog = dialog.set_directory(folder);
    }
    let Some(path) = pick(dialog, Pick::Save).await else {
        return;
    };
    match current.server.handle.save_as(path).await {
        Ok(()) => set_title(&app, current),
        Err(error) => report(
            &app,
            lang.t(
                "The show could not be saved.",
                "Impossibile salvare lo show.",
            ),
            &error,
        ),
    }
}

/// Window close (or Quit): asks about unsaved changes first.
/// How long closing the app waits for the cues that run at the close.
const CLOSE_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

async fn close(app: AppHandle) {
    let desktop = app.state::<Desktop>();
    let Ok(session) = desktop.session.try_lock() else {
        return;
    };
    if confirm_discard(&app, session.as_ref(), desktop.lang).await {
        // The cues that ask to run at the close, with time to end.
        if let Some(session) = session.as_ref() {
            let (ran, finished) = session.server.handle.close(CLOSE_WAIT).await;
            if ran > 0 && !finished {
                tracing::warn!(cues = ran, "closing without waiting for the closing cues");
            }
        }
        desktop.closing.store(true, Ordering::SeqCst);
        // Stage windows would keep the app running.
        for (label, window) in app.webview_windows() {
            if label != MAIN_WINDOW {
                let _ = window.destroy();
            }
        }
        if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
            let _ = window.close();
        }
    }
}

/// Whether the current show may be replaced or closed. With unsaved
/// changes the operator chooses to save them, throw them away or cancel.
async fn confirm_discard(app: &AppHandle, session: Option<&Session>, lang: Lang) -> bool {
    let Some(session) = session else {
        return true;
    };
    let dirty = session
        .server
        .handle
        .snapshot()
        .await
        .is_some_and(|snapshot| snapshot.dirty);
    if !dirty {
        return true;
    }

    let save = lang.t("Save", "Salva");
    let message = lang
        .t(
            "“{show}” has unsaved changes. Do you want to save them?",
            "Lo show “{show}” ha modifiche non salvate. Vuoi salvarle?",
        )
        .replace("{show}", &session.name());
    let dialog = app
        .dialog()
        .message(message)
        .title("MazzaLab")
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::YesNoCancelCustom(
            save.to_owned(),
            lang.t("Don't Save", "Non salvare").to_owned(),
            lang.t("Cancel", "Annulla").to_owned(),
        ));
    let dialog = match main_window(app) {
        Some(window) => dialog.parent(&window),
        None => dialog,
    };
    let (reply, answer) = oneshot::channel();
    dialog.show_with_result(move |result| {
        let _ = reply.send(result);
    });
    // Custom buttons come back as their label on some platforms and as
    // Yes/No on others.
    match answer.await.unwrap_or_default() {
        MessageDialogResult::Yes => {}
        MessageDialogResult::Custom(label) if label == save => {}
        MessageDialogResult::No => return discard(session),
        MessageDialogResult::Custom(label) if label == lang.t("Don't Save", "Non salvare") => {
            return discard(session);
        }
        _ => return false,
    }
    match session.server.handle.save().await {
        Ok(()) => true,
        Err(error) => {
            report(
                app,
                lang.t(
                    "The show could not be saved.",
                    "Impossibile salvare lo show.",
                ),
                &error,
            );
            false
        }
    }
}

/// The operator chose to throw the unsaved changes away: the autosave of
/// them goes too, or it would bring them back next time.
fn discard(session: &Session) -> bool {
    if let Some(show) = session.show() {
        mazzalab_project::discard_autosave(&show);
    }
    true
}

/// Opens `show` in the running server: what plays stops, and every window
/// and tablet follows the server to the new show.
async fn switch_to(
    app: &AppHandle,
    session: &mut Option<Session>,
    show: PathBuf,
    workspace: Workspace,
    recovered: bool,
) {
    let Some(current) = session.as_ref() else {
        return;
    };
    current
        .server
        .handle
        .open(workspace, Some(show), recovered)
        .await;
    set_title(app, current);
}

fn set_title(app: &AppHandle, session: &Session) {
    if let Some(window) = main_window(app) {
        let _ = window.set_title(&session.title());
    }
}

/// Keeps the window title on the open show, whoever opens it: a show can
/// also be opened from a browser on the network.
fn follow_title(app: AppHandle, session: &Session) {
    let handle = session.server.handle.clone();
    let mut updates = handle.subscribe();
    spawn(async move {
        let mut shown = handle.path();
        loop {
            match updates.recv().await {
                Ok(mazzalab_server::Update::Snapshot(_)) => {}
                Ok(_) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
            let path = handle.path();
            if path != shown {
                if let Some(window) = main_window(&app) {
                    let _ = window.set_title(&title(path.as_deref()));
                }
                if let Some(show) = &path {
                    remember(&app, show);
                }
                shown = path;
            }
        }
    });
}

fn main_window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(MAIN_WINDOW)
}

/// A file dialog for show files, attached to the main window.
fn show_dialog(app: &AppHandle, lang: Lang) -> FileDialogBuilder<Wry> {
    let dialog = app.dialog().file().add_filter(
        lang.t("MazzaLab show", "Show MazzaLab"),
        &[mazzalab_project::FILE_EXTENSION],
    );
    match main_window(app) {
        Some(window) => dialog.set_parent(&window),
        None => dialog,
    }
}

#[derive(Debug, Clone, Copy)]
enum Pick {
    Open,
    Save,
}

/// Shows a file dialog; `None` when it was cancelled. Saved shows always get
/// the show file extension.
async fn pick(dialog: FileDialogBuilder<Wry>, mode: Pick) -> Option<PathBuf> {
    let (reply, answer) = oneshot::channel();
    let reply = move |path: Option<FilePath>| {
        let _ = reply.send(path);
    };
    match mode {
        Pick::Open => dialog.pick_file(reply),
        Pick::Save => dialog.save_file(reply),
    }
    let mut path = answer.await.ok().flatten()?.into_path().ok()?;
    if matches!(mode, Pick::Save) && path.extension().is_none() {
        path.set_extension(mazzalab_project::FILE_EXTENSION);
    }
    Some(path)
}

/// Shows an error. Non-blocking: the caller just stops what it was doing.
fn report(app: &AppHandle, what: &str, error: &str) {
    tracing::error!(%error, "{what}");
    let dialog = app
        .dialog()
        .message(format!("{what}\n\n{error}"))
        .title("MazzaLab")
        .kind(MessageDialogKind::Error);
    match main_window(app) {
        Some(window) => dialog.parent(&window),
        None => dialog,
    }
    .show(|_| {});
}

fn initial_show(app: &App) -> Result<PathBuf, Box<dyn Error>> {
    if let Some(path) = std::env::args().skip(1).find(|arg| !arg.starts_with('-')) {
        return Ok(PathBuf::from(path));
    }
    let folder = app.path().document_dir()?.join("MazzaLab");
    std::fs::create_dir_all(&folder)?;
    Ok(folder.join("Untitled.mazzalab"))
}

fn show_name(path: &Path) -> String {
    mazzalab_server::show_name(path)
}

/// The built web UI: bundled as a resource in installers, or straight from
/// the web project while developing.
fn ui_dir(app: &App) -> Option<PathBuf> {
    let bundled = app.path().resource_dir().ok().map(|dir| dir.join("ui"));
    let development = Path::new(env!("CARGO_MANIFEST_DIR")).join("../mazzalab-web/dist");
    bundled
        .into_iter()
        .chain([development])
        .find(|dir| dir.join("index.html").is_file())
}

/// Folder that media paths in `show` are relative to.
fn base_dir(show: &Path) -> PathBuf {
    show.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

async fn start_server(
    show: &Path,
    workspace: Workspace,
    recovered: bool,
    ui_dir: Option<PathBuf>,
    screens: &Arc<DesktopScreens>,
) -> Result<RunningServer, Box<dyn Error>> {
    let base_dir = base_dir(show);
    let stage_screens = Arc::clone(screens);
    let outputs = move |completion: Completion| -> Vec<Box<dyn Output>> {
        vec![
            Box::new(StageScreens(Arc::clone(&stage_screens))),
            Box::new(LogOutput),
            Box::new(NetworkBackend::new(completion.clone())),
            Box::new(MidiBackend::new(completion.clone()).with_base_dir(&base_dir)),
            Box::new(LightingBackend::new(completion.clone())),
            Box::new(StageBackend::new()),
            Box::new(LtcBackend::new(completion.clone())),
            Box::new(AudioBackend::new(&base_dir, completion)),
        ]
    };
    let config = ServerConfig {
        show_path: Some(show.to_path_buf()),
        ui_dir,
        recovered,
        screens: Some(ScreensHandle(
            Arc::clone(screens) as Arc<dyn mazzalab_server::Screens>
        )),
        ..ServerConfig::default()
    };

    // The standard ports may be taken (e.g. by a headless server); fall back
    // to free ones rather than refusing to start.
    let fallback = ServerConfig {
        osc_port: 0,
        http_port: 0,
        ..config.clone()
    };
    match mazzalab_server::start(config, workspace.clone(), outputs.clone()).await {
        Ok(server) => Ok(server),
        Err(error) => {
            tracing::warn!(%error, "standard ports unavailable; using free ports");
            Ok(mazzalab_server::start(fallback, workspace, outputs).await?)
        }
    }
}
