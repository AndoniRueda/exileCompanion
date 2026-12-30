//! Login de GGG en una ventana incrustada (`WebView2`) para obtener tu `POESESSID` sin pegarlo a mano.
//!
//! La ventana carga **la página de login real de pathofexile.com**: usuario, contraseña y 2FA van solo a
//! GGG (incluido el login por Steam); este código no los ve ni los toca. Cuando detecta que ya hay sesión
//! (estás en pathofexile.com fuera de las páginas de login), lee la cookie `POESESSID` del almacén del
//! propio `WebView` y la devuelve; como respaldo, también la lee si cierras la ventana ya con la sesión
//! iniciada. El perfil del navegador es una carpeta temporal que se borra al terminar, así que no queda
//! sesión de GGG en claro en disco.
//!
//! Solo mientras dura este login hay un navegador (`WebView2`) en memoria; pensado para ejecutarse en un
//! proceso aparte y corto, que muere al terminar (no cuenta para el presupuesto de reposo).

/// Abre la ventana de login y devuelve el `POESESSID` si inicias sesión; `None` si cierras o falla.
#[cfg(windows)]
#[must_use]
pub fn capture_session() -> Option<String> {
    imp::run()
}

/// Sin `WebView2` (otras plataformas): no disponible.
#[cfg(not(windows))]
#[must_use]
pub fn capture_session() -> Option<String> {
    None
}

#[cfg(windows)]
#[allow(
    clippy::borrow_as_ptr,
    clippy::let_and_return,
    clippy::default_trait_access,
    clippy::doc_markdown
)] // código Win32/COM de bajo nivel
mod imp {
    use std::cell::RefCell;
    use std::sync::mpsc;

    use webview2_com::Microsoft::Web::WebView2::Win32::{
        CreateCoreWebView2EnvironmentWithOptions, ICoreWebView2, ICoreWebView2_2,
        ICoreWebView2Controller, ICoreWebView2Environment,
    };
    use webview2_com::{
        CoTaskMemPWSTR, CreateCoreWebView2ControllerCompletedHandler,
        CreateCoreWebView2EnvironmentCompletedHandler, GetCookiesCompletedHandler,
    };
    use windows_wv::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_wv::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    use windows_wv::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_wv::Win32::UI::WindowsAndMessaging::{
        self as wm, CW_USEDEFAULT, MSG, WNDCLASSW, WS_CAPTION, WS_SYSMENU, WS_VISIBLE,
    };
    use windows_wv::core::{Interface, PCWSTR, PWSTR, w};

    const LOGIN_URL: PCWSTR = w!("https://www.pathofexile.com/login");
    const COOKIE_URI: &str = "https://www.pathofexile.com";
    /// Temporizador que sondea si ya has iniciado sesión.
    const POLL_TIMER: usize = 1;

    thread_local! {
        /// Estado accesible desde el `wndproc` (todo corre en el mismo hilo).
        static CTX: RefCell<Option<Ctx>> = const { RefCell::new(None) };
    }

    struct Ctx {
        controller: ICoreWebView2Controller,
        webview: ICoreWebView2,
        /// Sesión capturada (se pone cuando se detecta login).
        session: Option<String>,
    }

    /// Carpeta temporal única para el perfil del `WebView` (se borra al salir).
    fn profile_dir() -> std::path::PathBuf {
        let mut d = std::env::temp_dir();
        d.push(format!("exileCompanion-login-{}", std::process::id()));
        d
    }

    /// Un `*mut PWSTR` de salida como `String`, liberando la memoria.
    unsafe fn pwstr_string(p: PWSTR) -> String {
        if p.is_null() {
            return String::new();
        }
        CoTaskMemPWSTR::from(p).to_string()
    }

    /// `POESESSID` del almacén de cookies de pathofexile.com, si existe y no está vacío. Lectura síncrona
    /// (bombea mensajes hasta que llega): se llama desde `WM_TIMER`/`WM_CLOSE`, nunca desde un callback del
    /// `WebView`, para no anidar bucles de mensajes dentro de otro.
    fn read_poesessid(webview: &ICoreWebView2) -> Option<String> {
        let wv2: ICoreWebView2_2 = webview.cast().ok()?;
        let manager = unsafe { wv2.CookieManager() }.ok()?;
        let (tx, rx) = mpsc::channel();
        let uri = CoTaskMemPWSTR::from(COOKIE_URI);
        GetCookiesCompletedHandler::wait_for_async_operation(
            Box::new(move |handler| unsafe {
                manager
                    .GetCookies(*uri.as_ref().as_pcwstr(), &handler)
                    .map_err(webview2_com::Error::WindowsError)
            }),
            Box::new(move |hr, list| {
                hr?;
                let mut found = None;
                if let Some(list) = list {
                    let mut count = 0u32;
                    unsafe {
                        let _ = list.Count(&mut count);
                        for i in 0..count {
                            let Ok(cookie) = list.GetValueAtIndex(i) else { continue };
                            let mut name = PWSTR::null();
                            let _ = cookie.Name(&mut name);
                            if pwstr_string(name) != "POESESSID" {
                                continue;
                            }
                            let mut value = PWSTR::null();
                            let _ = cookie.Value(&mut value);
                            let v = pwstr_string(value);
                            if !v.is_empty() {
                                found = Some(v);
                                break;
                            }
                        }
                    }
                }
                let _ = tx.send(found);
                Ok(())
            }),
        )
        .ok()?;
        rx.recv().ok().flatten()
    }

    /// URL actual del `WebView`.
    fn current_url(webview: &ICoreWebView2) -> String {
        let mut p = PWSTR::null();
        unsafe {
            if webview.Source(&mut p).is_err() {
                return String::new();
            }
            pwstr_string(p)
        }
    }

    /// Ya has iniciado sesión: estás en pathofexile.com pero fuera de las páginas de login/logout (durante
    /// el login por Steam el host es steamcommunity.com, así que no cuenta).
    fn logged_in(url: &str) -> bool {
        url.contains("pathofexile.com") && !url.contains("/login") && !url.contains("/logout")
    }

    /// Guarda la sesión en el contexto y cierra el bucle de mensajes.
    fn finish_with(session: String) {
        CTX.with(|c| {
            if let Some(ctx) = c.borrow_mut().as_mut() {
                ctx.session = Some(session);
            }
        });
        unsafe { wm::PostQuitMessage(0) };
    }

    /// Si estás en pathofexile.com con la sesión iniciada, captura el `POESESSID` y termina. El `POESESSID`
    /// solo se lee en una página con sesión: así nunca se guarda uno pre-login inservible.
    fn try_capture() {
        let (webview, already) = CTX.with(|c| {
            let b = c.borrow();
            b.as_ref()
                .map_or((None, true), |ctx| (Some(ctx.webview.clone()), ctx.session.is_some()))
        });
        if already {
            return;
        }
        let Some(webview) = webview else { return };
        if !logged_in(&current_url(&webview)) {
            return;
        }
        if let Some(sid) = read_poesessid(&webview) {
            finish_with(sid);
        }
    }

    extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        unsafe {
            match msg {
                // Cada tic: ¿ya has iniciado sesión?
                wm::WM_TIMER => {
                    try_capture();
                    LRESULT(0)
                }
                // Al cerrar: si ya estás con la sesión iniciada, la aprovecha (respaldo del sondeo).
                wm::WM_CLOSE => {
                    try_capture();
                    let _ = wm::DestroyWindow(hwnd);
                    LRESULT(0)
                }
                wm::WM_SIZE => {
                    CTX.with(|c| {
                        if let Some(ctx) = c.borrow().as_ref() {
                            let mut rect = RECT::default();
                            let _ = wm::GetClientRect(hwnd, &mut rect);
                            let _ = ctx.controller.SetBounds(rect);
                        }
                    });
                    LRESULT(0)
                }
                wm::WM_DESTROY => {
                    let _ = wm::KillTimer(Some(hwnd), POLL_TIMER);
                    wm::PostQuitMessage(0);
                    LRESULT(0)
                }
                _ => wm::DefWindowProcW(hwnd, msg, wp, lp),
            }
        }
    }

    fn create_window() -> Option<HWND> {
        unsafe {
            let hinstance: HINSTANCE = GetModuleHandleW(None).ok()?.into();
            let class = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                lpszClassName: w!("ExileCompanionLogin"),
                hInstance: hinstance,
                ..Default::default()
            };
            wm::RegisterClassW(&class);
            let hwnd = wm::CreateWindowExW(
                Default::default(),
                w!("ExileCompanionLogin"),
                w!("Inicia sesión en Path of Exile y cierra esta ventana al terminar"),
                WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                540,
                760,
                None,
                None,
                Some(hinstance),
                None,
            )
            .ok()?;
            Some(hwnd)
        }
    }

    /// Crea el entorno del `WebView` con un perfil temporal propio.
    fn create_environment(profile: &std::path::Path) -> Option<ICoreWebView2Environment> {
        let folder = CoTaskMemPWSTR::from(profile.to_string_lossy().as_ref());
        let (tx, rx) = mpsc::channel();
        CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
            Box::new(move |handler| unsafe {
                CreateCoreWebView2EnvironmentWithOptions(
                    PCWSTR::null(),
                    *folder.as_ref().as_pcwstr(),
                    None,
                    &handler,
                )
                .map_err(webview2_com::Error::WindowsError)
            }),
            Box::new(move |hr, env| {
                hr?;
                let _ = tx.send(env);
                Ok(())
            }),
        )
        .ok()?;
        rx.recv().ok().flatten()
    }

    fn create_controller(
        env: &ICoreWebView2Environment,
        hwnd: HWND,
    ) -> Option<ICoreWebView2Controller> {
        let (tx, rx) = mpsc::channel();
        let env = env.clone();
        CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
            Box::new(move |handler| unsafe {
                env.CreateCoreWebView2Controller(hwnd, &handler)
                    .map_err(webview2_com::Error::WindowsError)
            }),
            Box::new(move |hr, controller| {
                hr?;
                let _ = tx.send(controller);
                Ok(())
            }),
        )
        .ok()?;
        rx.recv().ok().flatten()
    }

    pub fn run() -> Option<String> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let profile = profile_dir();
        let result = run_inner(&profile);
        // El perfil (cookies de GGG) no se queda en disco: WebView2 lo mantiene bloqueado hasta que sus
        // procesos mueren (un par de segundos), así que se reintenta.
        for _ in 0..30 {
            if !profile.exists() || std::fs::remove_dir_all(&profile).is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
        result
    }

    fn run_inner(profile: &std::path::Path) -> Option<String> {
        let hwnd = create_window()?;
        let env = create_environment(profile)?;
        let controller = create_controller(&env, hwnd)?;
        let webview = unsafe { controller.CoreWebView2() }.ok()?;

        // Ajusta el WebView al tamaño de la ventana y lo muestra.
        unsafe {
            let mut rect = RECT::default();
            let _ = wm::GetClientRect(hwnd, &mut rect);
            let _ = controller.SetBounds(rect);
            let _ = controller.SetIsVisible(true);
        }
        CTX.with(|c| {
            *c.borrow_mut() = Some(Ctx {
                controller,
                webview: webview.clone(),
                session: None,
            });
        });

        unsafe {
            let _ = webview.Navigate(LOGIN_URL);
            wm::SetTimer(Some(hwnd), POLL_TIMER, 1000, None);
            let _ = wm::SetForegroundWindow(hwnd);
        }

        // Bucle de mensajes hasta que se capture la sesión o cierres la ventana.
        unsafe {
            let mut msg = MSG::default();
            while wm::GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = wm::TranslateMessage(&msg);
                wm::DispatchMessageW(&msg);
            }
        }

        // Recoge el resultado y suelta el WebView antes de borrar el perfil.
        let session = CTX.with(|c| {
            let ctx = c.borrow_mut().take();
            if let Some(ctx) = &ctx {
                unsafe {
                    let _ = ctx.controller.Close();
                }
            }
            ctx.and_then(|ctx| ctx.session)
        });
        unsafe {
            if wm::IsWindow(Some(hwnd)).as_bool() {
                let _ = wm::DestroyWindow(hwnd);
            }
        }
        session
    }
}
