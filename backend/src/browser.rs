use crate::store::Page;
pub(crate) mod responses;
use anyhow::Result;
use std::{
    path::Path,
    sync::mpsc::{Sender, channel},
};
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::{
    Win32::{
        Foundation::{HWND, RECT},
        UI::WindowsAndMessaging::GetClientRect,
    },
    core::{HSTRING, Interface, PCWSTR},
};

pub struct Browser {
    ctl: ICoreWebView2Controller,
    web: ICoreWebView2,
    hwnd: HWND,
}
impl Browser {
    pub fn new(hwnd: HWND, dir: &Path) -> Result<Self> {
        let (tx, rx) = channel();
        let data = HSTRING::from(dir.as_os_str());
        CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
            Box::new(move |handler| unsafe {
                CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &data, None, &handler)
                    .map_err(Into::into)
            }),
            Box::new(move |e, env| {
                e?;
                let _ = tx.send(env);
                Ok(())
            }),
        )?;
        let env = rx
            .recv()?
            .ok_or_else(|| anyhow::anyhow!("WebView2 初始化失败"))?;
        let (tx, rx) = channel();
        CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
            Box::new(move |handler| unsafe {
                env.CreateCoreWebView2Controller(hwnd, &handler)
                    .map_err(Into::into)
            }),
            Box::new(move |e, ctl| {
                e?;
                let _ = tx.send(ctl);
                Ok(())
            }),
        )?;
        let ctl = rx
            .recv()?
            .ok_or_else(|| anyhow::anyhow!("无法创建视频窗口"))?;
        let web = unsafe {
            ctl.SetIsVisible(true)?;
            ctl.SetZoomFactor(0.8)?;
            ctl.CoreWebView2()?
        };
        if let Ok(v) = web.cast::<ICoreWebView2_8>() {
            unsafe {
                v.SetIsMuted(true)?;
            }
        }
        unsafe {
            let settings = web.Settings()?.cast::<ICoreWebView2Settings4>()?;
            settings.SetIsPasswordAutosaveEnabled(false)?;
            settings.SetIsGeneralAutofillEnabled(false)?;
            let mut token = 0;
            web.add_NewWindowRequested(
                &NewWindowRequestedEventHandler::create(Box::new(|_, args| {
                    if let Some(a) = args {
                        a.SetHandled(true)?;
                    }
                    Ok(())
                })),
                &mut token,
            )?;
        }
        let this = Self { ctl, web, hwnd };
        this.resize()?;
        Ok(this)
    }
    pub fn resize(&self) -> Result<()> {
        unsafe {
            let mut rect = RECT::default();
            GetClientRect(self.hwnd, &mut rect)?;
            self.ctl.SetBounds(rect)?;
        }
        Ok(())
    }
    pub fn navigate(&self, bv: &str) -> Result<()> {
        self.navigate_to(&format!("https://www.bilibili.com/video/{bv}/"))
    }
    pub(crate) fn navigate_to(&self, url: &str) -> Result<()> {
        let url = HSTRING::from(url);
        unsafe {
            self.web.Navigate(&url)?;
        }
        Ok(())
    }
    pub fn login(&self) -> Result<()> {
        unsafe {
            self.ctl.SetZoomFactor(1.0)?;
            self.web.Navigate(windows::core::w!(
                "https://passport.bilibili.com/login?gourl=https%3A%2F%2Fwww.bilibili.com%2F"
            ))?;
        }
        Ok(())
    }
    pub fn redirected(&self) -> Result<bool> {
        let mut source = windows::core::PWSTR::null();
        unsafe {
            self.web.Source(&mut source)?;
        }
        Ok(take_pwstr(source).starts_with("https://www.bilibili.com/"))
    }
    pub fn open_identity(&self) -> Result<()> {
        unsafe {
            self.web.Navigate(windows::core::w!(
                "https://api.bilibili.com/x/web-interface/nav"
            ))?;
        }
        Ok(())
    }
    pub fn identity(&self, tx: Sender<Result<Option<crate::accounts::Identity>>>) -> Result<()> {
        // Read only the public profile fields from the account status document.
        // No script is ever evaluated in the sign-in form.
        let script = HSTRING::from(
            r#"(() => {
           if(location.href!=="https://api.bilibili.com/x/web-interface/nav") return null;
           const raw=document.querySelector("pre")?.textContent || document.body?.innerText;
           if(!raw)return null;
           try {
             const {code,data}=JSON.parse(raw);
             if(code===-101 || data?.isLogin===false)return {uid:"",name:""};
             if(code===0 && data?.isLogin===true && data.mid && data.uname)
                 return {uid:String(data.mid),name:String(data.uname)};
           }catch{}
           return null;
        })()"#,
        );
        let handler = ExecuteScriptCompletedHandler::create(Box::new(move |err, json| {
            let result = err
                .map_err(anyhow::Error::from)
                .and_then(|_| Ok(serde_json::from_str(&json)?));
            let _ = tx.send(result);
            Ok(())
        }));
        unsafe {
            self.web.ExecuteScript(&script, &handler)?;
        }
        Ok(())
    }
    pub fn read(
        &self,
        bv: &str,
        latest: bool,
        resume: &str,
        cursors: &str,
        check: bool,
        tx: Sender<Result<Option<Page>>>,
    ) -> Result<()> {
        let script = HSTRING::from(
            include_str!("read.js")
                .replace("__BV__", bv)
                .replace("/*check*/false", &check.to_string())
                .replace("__LATEST__", &latest.to_string())
                .replace("/*resume*/{}", resume)
                .replace("/*cursors*/{}", cursors),
        );
        self.extract(script, tx)
    }
    pub(crate) fn extract<T: serde::de::DeserializeOwned + Send + 'static>(
        &self,
        script: HSTRING,
        tx: Sender<Result<Option<T>>>,
    ) -> Result<()> {
        let handler = ExecuteScriptCompletedHandler::create(Box::new(move |err, json| {
            let result = err
                .map_err(anyhow::Error::from)
                .and_then(|_| Ok(serde_json::from_str::<Option<T>>(&json)?));
            let _ = tx.send(result);
            Ok(())
        }));
        unsafe {
            self.web.ExecuteScript(&script, &handler)?;
        }
        Ok(())
    }
}
impl Drop for Browser {
    fn drop(&mut self) {
        unsafe {
            let _ = self.ctl.Close();
        }
    }
}
