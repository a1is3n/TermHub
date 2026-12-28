//! Remote Desktop inside a tab: Windows' own RDP control (mstscax.dll, the one mstsc uses) in a
//! child window of ours. Everything here runs on the window's thread, as the control requires.

/// Where the connection stands, as last reported by the control.
#[derive(Clone, Copy, PartialEq, Debug)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum State {
    Connecting,
    Connected,
    /// Ended, with the control's reason code.
    Closed(i32),
}

/// What is needed to connect.
pub struct Target<'a> {
    pub address: &'a str,
    pub port: u16,
    pub username: &'a str,
    pub password: &'a str,
}

/// A rectangle in the window's own pixels: left, top, right, bottom.
pub type Px = [i32; 4];

/// The reason codes that mean "wrong user name or password" (or an account that may not sign in).
pub fn is_login_error(code: i32) -> bool {
    // SSL_ERR_LOGON_FAILURE, NO_SUCH_USER, ACCOUNT_LOCKED_OUT, PASSWORD_EXPIRED.
    matches!(code, 2055 | 2567 | 3335 | 3847)
}

/// "DOMAIN\user" as (domain, user); other forms (also user@domain) are all user name.
#[cfg_attr(not(windows), allow(dead_code))]
fn split_user(name: &str) -> (&str, &str) {
    name.trim().split_once('\\').unwrap_or(("", name.trim()))
}

/// The session's size for a view of this many pixels: even, and within what the protocol allows.
#[cfg_attr(not(windows), allow(dead_code))]
fn desktop_size(r: Px) -> (i32, i32) {
    let f = |v: i32| v.clamp(200, 8192) & !1;
    (f(r[2] - r[0]), f(r[3] - r[1]))
}

#[cfg(windows)]
pub use win::View;

#[cfg(windows)]
mod win {
    use super::{Px, State, Target, desktop_size, split_user};
    use std::cell::Cell;
    use std::ffi::c_void;
    use std::rc::Rc;
    use windows::Win32::Foundation::{E_NOTIMPL, HWND};
    use windows::Win32::Graphics::Gdi::{CombineRgn, CreateRectRgn, DeleteObject, RGN_DIFF, SetWindowRgn};
    use windows::Win32::System::Com::{
        DISPATCH_FLAGS, DISPATCH_METHOD, DISPATCH_PROPERTYGET, DISPATCH_PROPERTYPUT, DISPPARAMS, EXCEPINFO, IConnectionPoint,
        IConnectionPointContainer, IDispatch, IDispatch_Impl, IDispatch_Vtbl, ITypeInfo,
    };
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
    use windows::Win32::System::Ole::{DISPID_PROPERTYPUT, OleInitialize};
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, IsChild, SW_HIDE, SW_SHOWNA, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos, ShowWindow, WINDOW_EX_STYLE, WS_CHILD,
        WS_CLIPCHILDREN, WS_CLIPSIBLINGS,
    };
    use windows::core::{BSTR, GUID, HRESULT, HSTRING, IUnknown, Interface, PCWSTR, Result, implement, interface, s, w};

    /// MsRdpClient10/9/8/7NotSafeForScripting: the newest one this Windows has is used.
    const CONTROLS: [&str; 4] = [
        "{A0C63C30-F08D-4AB4-907C-34905D770C7D}",
        "{8B918B82-7985-4C24-89DF-C33AD2BBFBCD}",
        "{A3BC03A0-041D-42E3-AD22-882B7865C9C5}",
        "{54D38BF7-B1EF-4479-9674-1BD6EA465258}",
    ];
    /// The control's event interface. Events come through IDispatch, but the control refuses a
    /// receiver (CONNECT_E_CANNOTCONNECT) that does not also answer to this interface's own id.
    #[interface("336d5562-efa8-482e-8cb3-c5c0fc7a7db6")]
    unsafe trait IMsTscAxEvents: IDispatch {}
    impl IMsTscAxEvents_Impl for Sink_Impl {}

    /// IMsTscNonScriptable: its first own method is put_ClearTextPassword.
    const NON_SCRIPTABLE: GUID = GUID::from_u128(0xc1e6743a_41c1_4a74_832a_0dd06c1c7a0e);

    const ON_CONNECTED: i32 = 2;
    const ON_LOGIN_COMPLETE: i32 = 3;
    const ON_DISCONNECTED: i32 = 4;
    const ON_FATAL_ERROR: i32 = 10;

    /// Receives the control's events. It only notes them: the window acts on its next frame, never
    /// from inside a call made by the control.
    #[implement(IMsTscAxEvents)]
    struct Sink {
        state: Rc<Cell<State>>,
        ctx: egui::Context,
    }

    impl IDispatch_Impl for Sink_Impl {
        fn GetTypeInfoCount(&self) -> Result<u32> {
            Ok(0)
        }
        fn GetTypeInfo(&self, _: u32, _: u32) -> Result<ITypeInfo> {
            Err(E_NOTIMPL.into())
        }
        fn GetIDsOfNames(&self, _: *const GUID, _: *const PCWSTR, _: u32, _: u32, _: *mut i32) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn Invoke(
            &self,
            id: i32,
            _: *const GUID,
            _: u32,
            _: DISPATCH_FLAGS,
            params: *const DISPPARAMS,
            _: *mut VARIANT,
            _: *mut EXCEPINFO,
            _: *mut u32,
        ) -> Result<()> {
            let first = || unsafe {
                let p = params.as_ref()?;
                if p.cArgs == 0 || p.rgvarg.is_null() {
                    return None;
                }
                i32::try_from(&*p.rgvarg).ok()
            };
            match id {
                ON_CONNECTED | ON_LOGIN_COMPLETE => self.state.set(State::Connected),
                ON_DISCONNECTED => self.state.set(State::Closed(first().unwrap_or(0))),
                ON_FATAL_ERROR => self.state.set(State::Closed(-1)),
                _ => return Ok(()),
            }
            self.ctx.request_repaint();
            Ok(())
        }
    }

    // ---------- calls by name on the control ----------

    fn invoke(d: &IDispatch, name: &str, flags: DISPATCH_FLAGS, args: &mut [VARIANT]) -> Result<VARIANT> {
        let wide = HSTRING::from(name);
        let mut id = 0;
        let mut named = DISPID_PROPERTYPUT;
        // Arguments travel last to first.
        args.reverse();
        let mut p = DISPPARAMS { rgvarg: args.as_mut_ptr(), cArgs: args.len() as u32, ..Default::default() };
        if flags == DISPATCH_PROPERTYPUT {
            p.rgdispidNamedArgs = &mut named;
            p.cNamedArgs = 1;
        }
        let mut out = VARIANT::default();
        // Setting a property gives nothing back.
        let result = (flags != DISPATCH_PROPERTYPUT).then_some(&mut out as *mut VARIANT);
        unsafe {
            d.GetIDsOfNames(&GUID::zeroed(), &PCWSTR(wide.as_ptr()), 1, 0, &mut id)?;
            d.Invoke(id, &GUID::zeroed(), 0, flags, &p, result, None, None)?;
        }
        Ok(out)
    }

    fn put(d: &IDispatch, name: &str, v: impl Into<VARIANT>) -> Result<()> {
        invoke(d, name, DISPATCH_PROPERTYPUT, &mut [v.into()]).map(|_| ())
    }

    fn get(d: &IDispatch, name: &str) -> Result<VARIANT> {
        invoke(d, name, DISPATCH_PROPERTYGET, &mut [])
    }

    fn call(d: &IDispatch, name: &str, args: &mut [VARIANT]) -> Result<VARIANT> {
        invoke(d, name, DISPATCH_METHOD, args)
    }

    /// The newest of the control's `AdvancedSettings9` ... `AdvancedSettings2` objects.
    fn advanced(d: &IDispatch) -> Result<IDispatch> {
        let mut last = Err(E_NOTIMPL.into());
        for n in (2..=9).rev() {
            last = get(d, &format!("AdvancedSettings{n}")).and_then(|v| IDispatch::try_from(&v));
            if last.is_ok() {
                break;
            }
        }
        last
    }

    fn put_password(control: &IDispatch, settings: &IDispatch, password: &str) -> Result<()> {
        // The documented way first, then the settings object.
        type Put = unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT;
        let mut raw = std::ptr::null_mut();
        unsafe {
            if control.query(&NON_SCRIPTABLE, &mut raw).is_ok() && !raw.is_null() {
                let object = IUnknown::from_raw(raw);
                let text = BSTR::from(password);
                // Slots 0..=2 are IUnknown's own.
                let table = *(object.as_raw() as *const *const Put);
                if (*table.add(3))(object.as_raw(), text.as_ptr() as *mut c_void).is_ok() {
                    return Ok(());
                }
            }
        }
        put(settings, "ClearTextPassword", password)
    }

    // ---------- the view ----------

    /// Windows' ActiveX host (atl.dll, part of Windows): makes the "AtlAxWin" window class and
    /// returns the function that gives the control living in such a window.
    type GetControl = unsafe extern "system" fn(HWND, *mut *mut c_void) -> HRESULT;
    fn host_class() -> std::result::Result<GetControl, String> {
        type Init = unsafe extern "system" fn() -> i32;
        unsafe {
            let lib = LoadLibraryExW(w!("atl.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).map_err(|e| format!("atl.dll: {e}"))?;
            let (Some(init), Some(get)) = (GetProcAddress(lib, s!("AtlAxWinInit")), GetProcAddress(lib, s!("AtlAxGetControl"))) else {
                return Err("atl.dll eksik".into());
            };
            let init: Init = std::mem::transmute(init);
            if init() == 0 {
                return Err("ActiveX penceresi hazırlanamadı".into());
            }
            Ok(std::mem::transmute::<unsafe extern "system" fn() -> isize, GetControl>(get))
        }
    }

    /// A child window that goes away with this value, also when setting it up fails half way.
    struct Host(HWND);
    impl Drop for Host {
        fn drop(&mut self) {
            unsafe {
                let _ = DestroyWindow(self.0);
            }
        }
    }

    pub struct View {
        control: IDispatch,
        events: Option<(IConnectionPoint, u32)>,
        state: Rc<Cell<State>>,
        parent: HWND,
        rect: Px,
        holes: Vec<Px>,
        visible: bool,
        /// Session size last asked for, when the view's size last changed, and tries so far.
        session: (i32, i32, u32),
        changed_at: f64,
        tries: u32,
        // Last: the window outlives the control's own clean-up above.
        host: Host,
    }

    impl View {
        /// Makes the control inside window `parent` at `rect` and starts connecting.
        pub fn connect(parent: isize, rect: Px, t: &Target, ctx: egui::Context) -> std::result::Result<Self, String> {
            let parent = HWND(parent as *mut c_void);
            let get_control = host_class()?;
            let (w, h) = (rect[2] - rect[0], rect[3] - rect[1]);
            let mut host = None;
            unsafe {
                let _ = OleInitialize(None);
                for id in CONTROLS {
                    let style = WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS;
                    let made = CreateWindowExW(
                        WINDOW_EX_STYLE(0),
                        w!("AtlAxWin"),
                        &HSTRING::from(id),
                        style,
                        rect[0],
                        rect[1],
                        w,
                        h,
                        Some(parent),
                        None,
                        None,
                        None,
                    );
                    if let Ok(hwnd) = made {
                        host = Some(Host(hwnd));
                        break;
                    }
                }
            }
            let host = host.ok_or("Windows'un Uzak Masaüstü bileşeni açılamadı")?;
            let mut raw = std::ptr::null_mut();
            let control: IDispatch = unsafe {
                get_control(host.0, &mut raw).ok().map_err(|e| e.to_string())?;
                if raw.is_null() {
                    return Err("Uzak Masaüstü bileşeni bulunamadı".into());
                }
                IUnknown::from_raw(raw).cast().map_err(|e| e.to_string())?
            };
            let state = Rc::new(Cell::new(State::Connecting));
            let mut view = View {
                control,
                events: None,
                state: state.clone(),
                parent,
                rect,
                holes: Vec::new(),
                visible: false,
                session: (0, 0, 100),
                changed_at: 0.0,
                tries: 0,
                host,
            };
            let mut step = "";
            view.start(t, Sink { state, ctx }, &mut step).map_err(|e| format!("Uzak Masaüstü başlatılamadı ({step}): {e}"))?;
            Ok(view)
        }

        /// `step` names what was being done, for the message when it fails.
        fn start(&mut self, t: &Target, sink: Sink, step: &mut &'static str) -> Result<()> {
            *step = "olaylar";
            let c = &self.control;
            let sink: IMsTscAxEvents = sink.into();
            unsafe {
                let point = c.cast::<IConnectionPointContainer>()?.FindConnectionPoint(&IMsTscAxEvents::IID)?;
                let cookie = point.Advise(&*sink)?;
                self.events = Some((point, cookie));
            }
            *step = "adres ve kullanıcı";
            let (w, h) = desktop_size(self.rect);
            let (domain, user) = split_user(t.username);
            put(c, "Server", t.address)?;
            put(c, "UserName", user)?;
            if !domain.is_empty() {
                put(c, "Domain", domain)?;
            }
            *step = "boyut";
            put(c, "DesktopWidth", w)?;
            put(c, "DesktopHeight", h)?;
            self.session = (w, h, 100);
            *step = "ayarlar";
            let a = advanced(c)?;
            put(&a, "RDPPort", t.port as i32)?;
            // Network Level Authentication, and a warning when the server cannot prove who it is.
            *step = "güvenlik";
            put(&a, "EnableCredSspSupport", true)?;
            put(&a, "AuthenticationLevel", 2i32)?;
            *step = "parola";
            put_password(c, &a, t.password)?;
            // Niceties: an older control may lack one, and the session works without them.
            let _ = put(c, "ColorDepth", 32i32);
            let _ = put(c, "ConnectingText", "Bağlanıyor…");
            let _ = put(&a, "SmartSizing", true);
            let _ = put(&a, "RedirectClipboard", true);
            *step = "bağlanma";
            call(c, "Connect", &mut []).map(|_| ())
        }

        pub fn state(&self) -> State {
            self.state.get()
        }

        /// Windows' own words for why the connection ended.
        pub fn reason(&self, code: i32) -> String {
            let extended = get(&self.control, "ExtendedDisconnectReason").ok().and_then(|v| i32::try_from(&v).ok()).unwrap_or(0);
            call(&self.control, "GetErrorDescription", &mut [VARIANT::from(code as u32), VARIANT::from(extended as u32)])
                .ok()
                .and_then(|v| BSTR::try_from(&v).ok())
                .map(|b| b.to_string().split_whitespace().collect::<Vec<_>>().join(" "))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| format!("Bağlantı kapandı (kod {code})"))
        }

        /// Puts the view at `rect`, leaving `holes` free for menus drawn over it (a child window
        /// always covers what we draw ourselves).
        pub fn place(&mut self, rect: Px, holes: Vec<Px>, visible: bool, now: f64) {
            unsafe {
                let moved = visible && rect != self.rect;
                if moved {
                    self.rect = rect;
                    self.changed_at = now;
                    self.tries = 0;
                    let _ = SetWindowPos(self.host.0, None, rect[0], rect[1], rect[2] - rect[0], rect[3] - rect[1], SWP_NOZORDER | SWP_NOACTIVATE);
                }
                if visible && (holes != self.holes || (moved && !holes.is_empty())) {
                    if holes.is_empty() {
                        SetWindowRgn(self.host.0, None, true);
                    } else {
                        let all = CreateRectRgn(0, 0, rect[2] - rect[0], rect[3] - rect[1]);
                        for o in &holes {
                            let hole = CreateRectRgn(o[0] - rect[0], o[1] - rect[1], o[2] - rect[0], o[3] - rect[1]);
                            CombineRgn(Some(all), Some(all), Some(hole), RGN_DIFF);
                            let _ = DeleteObject(hole.into());
                        }
                        // Windows owns `all` from here on.
                        SetWindowRgn(self.host.0, Some(all), true);
                    }
                    self.holes = holes;
                }
                if visible != self.visible {
                    self.visible = visible;
                    if !visible {
                        self.release_focus();
                    }
                    let _ = ShowWindow(self.host.0, if visible { SW_SHOWNA } else { SW_HIDE });
                }
            }
        }

        /// Asks the server for a desktop of the view's size once it has stopped changing. Until then,
        /// and with servers that cannot do it, the picture is scaled. True while there is more to do.
        pub fn fit(&mut self, now: f64, scale: f32) -> bool {
            let (w, h) = desktop_size(self.rect);
            let percent = ((scale * 100.0).round() as u32).clamp(100, 500);
            if self.state() != State::Connected || self.session == (w, h, percent) || self.tries >= 5 {
                return false;
            }
            if now - self.changed_at < 0.7 {
                return true;
            }
            self.changed_at = now;
            self.tries += 1;
            let mut args = [w as u32, h as u32, w as u32, h as u32, 0, percent, 100].map(VARIANT::from);
            if call(&self.control, "UpdateSessionDisplaySettings", &mut args).is_ok() {
                self.session = (w, h, percent);
                return false;
            }
            true
        }

        pub fn has_focus(&self) -> bool {
            unsafe {
                let f = GetFocus();
                !f.is_invalid() && (f == self.host.0 || IsChild(self.host.0, f).as_bool())
            }
        }

        pub fn focus(&self) {
            unsafe {
                let _ = SetFocus(Some(self.host.0));
            }
        }

        /// Gives the keyboard back to our own window.
        pub fn release_focus(&self) {
            if self.has_focus() {
                unsafe {
                    let _ = SetFocus(Some(self.parent));
                }
            }
        }
    }

    impl Drop for View {
        fn drop(&mut self) {
            self.release_focus();
            if let Some((point, cookie)) = self.events.take() {
                unsafe {
                    let _ = point.Unadvise(cookie);
                }
            }
            if !matches!(self.state(), State::Closed(_)) {
                let _ = call(&self.control, "Disconnect", &mut []);
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn control_accepts_the_event_receiver() {
            let state = Rc::new(Cell::new(State::Connecting));
            let sink: IDispatch = IMsTscAxEvents::from(Sink { state: state.clone(), ctx: egui::Context::default() }).cast().unwrap();
            // What the control does in Advise: ask for the event interface, then call it as IDispatch.
            let mut raw = std::ptr::null_mut();
            unsafe {
                sink.query(&IMsTscAxEvents::IID, &mut raw).ok().unwrap();
                let events = IDispatch::from_raw(raw);
                assert!(sink.cast::<IDispatch>().is_ok());
                let none = DISPPARAMS::default();
                events.Invoke(ON_CONNECTED, &GUID::zeroed(), 0, DISPATCH_METHOD, &none, None, None, None).unwrap();
                assert_eq!(state.get(), State::Connected);
                let mut code = [VARIANT::from(2055i32)];
                let one = DISPPARAMS { rgvarg: code.as_mut_ptr(), cArgs: 1, ..Default::default() };
                events.Invoke(ON_DISCONNECTED, &GUID::zeroed(), 0, DISPATCH_METHOD, &one, None, None, None).unwrap();
                assert_eq!(state.get(), State::Closed(2055));
            }
        }
    }
}

/// Elsewhere there is no such control; `connect` says so and no view ever exists.
#[cfg(not(windows))]
pub struct View(std::convert::Infallible);

#[cfg(not(windows))]
impl View {
    pub fn connect(_parent: isize, _rect: Px, _t: &Target, _ctx: egui::Context) -> Result<Self, String> {
        Err("Uzak Masaüstü yalnız Windows'ta açılır".into())
    }
    pub fn state(&self) -> State {
        match self.0 {}
    }
    pub fn reason(&self, _code: i32) -> String {
        match self.0 {}
    }
    pub fn place(&mut self, _rect: Px, _holes: Vec<Px>, _visible: bool, _now: f64) {
        match self.0 {}
    }
    pub fn fit(&mut self, _now: f64, _scale: f32) -> bool {
        match self.0 {}
    }
    pub fn has_focus(&self) -> bool {
        match self.0 {}
    }
    pub fn focus(&self) {
        match self.0 {}
    }
    pub fn release_focus(&self) {
        match self.0 {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_names_and_sizes() {
        assert_eq!(split_user("OFIS\\ayse"), ("OFIS", "ayse"));
        assert_eq!(split_user(" ayse@ofis.local "), ("", "ayse@ofis.local"));
        assert_eq!(desktop_size([220, 42, 1501, 843]), (1280, 800));
        assert_eq!(desktop_size([0, 0, 50, 20000]), (200, 8192));
        assert!(is_login_error(2055) && !is_login_error(1));
    }
}
