use crate::{accounts::Identity, browser::Browser};
use anyhow::{Result, ensure};
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::HWND,
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
        UI::WindowsAndMessaging::*,
    },
    core::w,
};

pub struct Login {
    pub id: i64,
    pub rx: Receiver<Result<Option<Identity>>>,
    pub expected: Option<String>,
    stop: Sender<()>,
}
impl Drop for Login {
    fn drop(&mut self) {
        let _ = self.stop.send(());
    }
}
impl Login {
    pub fn start(id: i64, dir: PathBuf, expected: Option<String>) -> Self {
        let (tx, rx) = mpsc::channel();
        let (stop, cancel) = mpsc::channel();
        thread::spawn(move || {
            let _ = tx.send(sign_in(&dir, cancel));
        });
        Self {
            id,
            rx,
            expected,
            stop,
        }
    }
    pub fn cancel(&self) {
        let _ = self.stop.send(());
    }
}
struct Apartment;
impl Apartment {
    fn init() -> Result<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        }
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}
struct Window(HWND);
impl Window {
    fn new(login: bool) -> Result<Self> {
        unsafe {
            let style = if login { WS_OVERLAPPEDWINDOW } else { WS_POPUP };
            let w = GetSystemMetrics(SM_CXSCREEN);
            let h = GetSystemMetrics(SM_CYSCREEN);
            let width = 1060.min(w - 36);
            let height = 735.min(h - 90);
            Ok(Self(CreateWindowExW(
                Default::default(),
                w!("STATIC"),
                w!("登录哔哩哔哩  ·  passport.bilibili.com"),
                style,
                (w - width) / 2,
                (h - height) / 2,
                width,
                height,
                None,
                None,
                None,
                None,
            )?))
        }
    }
    fn alive(&self) -> bool {
        unsafe { IsWindow(Some(self.0)).as_bool() }
    }
}
impl Drop for Window {
    fn drop(&mut self) {
        if self.alive() {
            unsafe {
                let _ = DestroyWindow(self.0);
            }
        }
    }
}
pub(crate) fn pump() {
    unsafe {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    thread::sleep(Duration::from_millis(18));
}
pub fn verify(web: &Browser, cancel: &Receiver<()>) -> Result<Option<Identity>> {
    let (tx, rx) = mpsc::channel();
    web.open_identity()?;
    let start = Instant::now();
    let mut next = Instant::now();
    loop {
        pump();
        ensure!(cancel.try_recv().is_err(), "验证已取消");
        ensure!(
            start.elapsed() < Duration::from_secs(16),
            "未能确认登录状态，请检查网络后重试"
        );
        if let Ok(msg) = rx.try_recv() {
            let who: Option<Identity> = msg?;
            if let Some(who) = who {
                return Ok((!who.uid.is_empty()).then_some(who));
            }
        }
        if Instant::now() >= next {
            web.identity(tx.clone())?;
            next = Instant::now() + Duration::from_millis(350);
        }
    }
}
#[cfg(test)]
pub fn check_guest(dir: &Path) -> Result<Option<Identity>> {
    let _com = Apartment::init()?;
    let window = Window::new(false)?;
    let browser = Browser::new(window.0, dir)?;
    verify(&browser, &mpsc::channel().1)
}
fn sign_in(dir: &Path, cancel: Receiver<()>) -> Result<Option<Identity>> {
    let _com = Apartment::init()?;
    let window = Window::new(true)?;
    let browser = Browser::new(window.0, dir)?;
    browser.login()?;
    unsafe {
        let _ = ShowWindow(window.0, SW_SHOW);
        let _ = SetForegroundWindow(window.0);
    }
    let start = Instant::now();
    let mut next = Instant::now();
    while window.alive() {
        if cancel.try_recv().is_ok() {
            return Ok(None);
        }
        ensure!(
            start.elapsed() < Duration::from_secs(600),
            "登录超时，请重新登录"
        );
        if Instant::now() >= next {
            browser.resize()?;
            if browser.redirected()? {
                unsafe {
                    let _ = ShowWindow(window.0, SW_HIDE);
                }
                let probe = Window::new(false)?;
                let web = Browser::new(probe.0, dir)?;
                let who = verify(&web, &cancel)?;
                ensure!(who.is_some(), "B 站尚未确认登录，请重新登录");
                return Ok(who);
            }
            next = Instant::now() + Duration::from_millis(200);
        }
        pump();
    }
    Ok(None)
}
