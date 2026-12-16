#![allow(non_snake_case)]
//! Windows 10 (builds 19041–19045) implementation.
//!
//! Uses the shell's own virtual desktop interfaces (the ones Task View uses),
//! reached through the ImmersiveShell service provider. They are undocumented:
//! the GUIDs and method order below are the Windows 10 2004+ ones, stable
//! since 2020. Only the method prefix each interface needs is declared: the
//! vtable order is what matters, not the trailing methods.

use super::{Capabilities, DesktopApi, DesktopInfo};
use crate::winutil;
use anyhow::{anyhow, bail, Context, Result};
use std::ffi::c_void;
use std::ptr::null_mut;
use windows::core::{interface, Interface, GUID, HRESULT, HSTRING, IUnknown, IUnknown_Vtbl};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CoCreateInstance, IServiceProvider, CLSCTX_ALL, CLSCTX_LOCAL_SERVER};
use windows::Win32::UI::Shell::Common::IObjectArray;
use windows::Win32::UI::Shell::{IVirtualDesktopManager, VirtualDesktopManager};

const CLSID_IMMERSIVE_SHELL: GUID = GUID::from_u128(0xC2F03A33_21F5_47FA_B4BB_156362A2F239);
const SID_VDM_INTERNAL: GUID = GUID::from_u128(0xC5E0CDCA_7B6E_41B2_9FC4_D93975CC467B);
const SID_PINNED_APPS: GUID = GUID::from_u128(0xB5A399E7_1C87_46B8_88E9_FC5747B171BD);

#[interface("FF72FFDD-BE7E-43FC-9C03-AD81681E88E4")]
unsafe trait IVirtualDesktop: IUnknown {
    unsafe fn IsViewVisible(&self, view: *mut c_void, visible: *mut i32) -> HRESULT;
    unsafe fn GetId(&self, id: *mut GUID) -> HRESULT;
}

#[interface("F31574D6-B682-4CDC-BD56-1827860ABEC6")]
unsafe trait IVirtualDesktopManagerInternal: IUnknown {
    unsafe fn GetCount(&self, count: *mut i32) -> HRESULT;
    unsafe fn MoveViewToDesktop(&self, view: *mut c_void, desktop: *mut c_void) -> HRESULT;
    unsafe fn CanViewMoveDesktops(&self, view: *mut c_void, can: *mut i32) -> HRESULT;
    unsafe fn GetCurrentDesktop(&self, desktop: *mut *mut c_void) -> HRESULT;
    unsafe fn GetDesktops(&self, desktops: *mut *mut c_void) -> HRESULT;
    unsafe fn GetAdjacentDesktop(&self, from: *mut c_void, dir: i32, out: *mut *mut c_void) -> HRESULT;
    unsafe fn SwitchDesktop(&self, desktop: *mut c_void) -> HRESULT;
    unsafe fn CreateDesktop(&self, desktop: *mut *mut c_void) -> HRESULT;
    unsafe fn RemoveDesktop(&self, desktop: *mut c_void, fallback: *mut c_void) -> HRESULT;
    unsafe fn FindDesktop(&self, id: *const GUID, desktop: *mut *mut c_void) -> HRESULT;
}

/// Same as above plus naming (Windows 10 2004+).
#[interface("0F3A72B0-4566-487E-9A33-4ED302F6D6CE")]
unsafe trait IVirtualDesktopManagerInternal2: IUnknown {
    unsafe fn GetCount(&self, count: *mut i32) -> HRESULT;
    unsafe fn MoveViewToDesktop(&self, view: *mut c_void, desktop: *mut c_void) -> HRESULT;
    unsafe fn CanViewMoveDesktops(&self, view: *mut c_void, can: *mut i32) -> HRESULT;
    unsafe fn GetCurrentDesktop(&self, desktop: *mut *mut c_void) -> HRESULT;
    unsafe fn GetDesktops(&self, desktops: *mut *mut c_void) -> HRESULT;
    unsafe fn GetAdjacentDesktop(&self, from: *mut c_void, dir: i32, out: *mut *mut c_void) -> HRESULT;
    unsafe fn SwitchDesktop(&self, desktop: *mut c_void) -> HRESULT;
    unsafe fn CreateDesktop(&self, desktop: *mut *mut c_void) -> HRESULT;
    unsafe fn RemoveDesktop(&self, desktop: *mut c_void, fallback: *mut c_void) -> HRESULT;
    unsafe fn FindDesktop(&self, id: *const GUID, desktop: *mut *mut c_void) -> HRESULT;
    unsafe fn Unknown1(&self, desktop: *mut c_void, a: *mut *mut c_void, b: *mut *mut c_void) -> HRESULT;
    unsafe fn SetName(&self, desktop: *mut c_void, name: *mut c_void) -> HRESULT;
}

#[interface("1841C6D7-4F9D-42C0-AF41-8747538F10E5")]
unsafe trait IApplicationViewCollection: IUnknown {
    unsafe fn GetViews(&self, arr: *mut *mut c_void) -> HRESULT;
    unsafe fn GetViewsByZOrder(&self, arr: *mut *mut c_void) -> HRESULT;
    unsafe fn GetViewsByAppUserModelId(&self, id: *const u16, arr: *mut *mut c_void) -> HRESULT;
    unsafe fn GetViewForHwnd(&self, hwnd: *mut c_void, view: *mut *mut c_void) -> HRESULT;
}

#[interface("4CE81583-1E4C-4632-A621-07A53543148F")]
unsafe trait IVirtualDesktopPinnedApps: IUnknown {
    unsafe fn IsAppIdPinned(&self, id: *const u16, pinned: *mut i32) -> HRESULT;
    unsafe fn PinAppID(&self, id: *const u16) -> HRESULT;
    unsafe fn UnpinAppID(&self, id: *const u16) -> HRESULT;
    unsafe fn IsViewPinned(&self, view: *mut c_void, pinned: *mut i32) -> HRESULT;
    unsafe fn PinView(&self, view: *mut c_void) -> HRESULT;
    unsafe fn UnpinView(&self, view: *mut c_void) -> HRESULT;
}

pub struct Win10Api {
    mgr: IVirtualDesktopManagerInternal,
    mgr2: Option<IVirtualDesktopManagerInternal2>,
    views: IApplicationViewCollection,
    pinned: Option<IVirtualDesktopPinnedApps>,
    public: IVirtualDesktopManager,
}

impl Win10Api {
    /// COM must already be initialized on this thread.
    pub fn new() -> Result<Self> {
        unsafe {
            let sp: IServiceProvider = CoCreateInstance(&CLSID_IMMERSIVE_SHELL, None, CLSCTX_LOCAL_SERVER)
                .context("cannot reach the Windows shell (ImmersiveShell)")?;
            let mgr: IVirtualDesktopManagerInternal = sp
                .QueryService(&SID_VDM_INTERNAL)
                .context("IVirtualDesktopManagerInternal not found: unknown Windows build")?;
            let mgr2 = sp.QueryService::<IVirtualDesktopManagerInternal2>(&SID_VDM_INTERNAL).ok();
            let views: IApplicationViewCollection = sp
                .QueryService(&IApplicationViewCollection::IID)
                .context("IApplicationViewCollection not found")?;
            let pinned = sp.QueryService::<IVirtualDesktopPinnedApps>(&SID_PINNED_APPS).ok();
            let public: IVirtualDesktopManager =
                CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_ALL).context("IVirtualDesktopManager")?;
            Ok(Self { mgr, mgr2, views, pinned, public })
        }
    }

    fn desktops(&self) -> Result<Vec<IVirtualDesktop>> {
        unsafe {
            let mut p = null_mut();
            self.mgr.GetDesktops(&mut p).ok()?;
            let arr = IObjectArray::from_raw(p);
            let n = arr.GetCount()?;
            (0..n).map(|i| Ok(arr.GetAt::<IVirtualDesktop>(i)?)).collect()
        }
    }

    fn desktop_at(&self, index: usize) -> Result<IVirtualDesktop> {
        let mut all = self.desktops()?;
        if index >= all.len() {
            bail!("there is no desktop {} (there are {})", index + 1, all.len());
        }
        Ok(all.swap_remove(index))
    }

    fn id_of(d: &IVirtualDesktop) -> Result<GUID> {
        let mut g = GUID::zeroed();
        unsafe { d.GetId(&mut g).ok()? };
        Ok(g)
    }

    fn index_of(&self, id: &GUID) -> Result<Option<usize>> {
        for (i, d) in self.desktops()?.iter().enumerate() {
            if Self::id_of(d)? == *id {
                return Ok(Some(i));
            }
        }
        Ok(None)
    }

    fn view_for(&self, hwnd: HWND) -> Result<IUnknown> {
        unsafe {
            let mut p = null_mut();
            self.views
                .GetViewForHwnd(hwnd.0, &mut p)
                .ok()
                .context("this window cannot be moved between desktops")?;
            if p.is_null() {
                bail!("this window cannot be moved between desktops");
            }
            Ok(IUnknown::from_raw(p))
        }
    }

    fn pinned_apps(&self) -> Result<&IVirtualDesktopPinnedApps> {
        self.pinned.as_ref().ok_or_else(|| anyhow!("pinning is not available on this build"))
    }
}

impl DesktopApi for Win10Api {
    fn backend_name(&self) -> &'static str {
        "win10"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            rename: self.mgr2.is_some(),
            pin: self.pinned.is_some(),
            native_wallpaper_per_desktop: false,
            native_reorder: false,
        }
    }

    fn list(&self) -> Result<Vec<DesktopInfo>> {
        self.desktops()?
            .iter()
            .enumerate()
            .map(|(index, d)| {
                let id = Self::id_of(d)?;
                Ok(DesktopInfo { index, id, name: winutil::desktop_name(&id) })
            })
            .collect()
    }

    fn count(&self) -> Result<usize> {
        let mut n = 0;
        unsafe { self.mgr.GetCount(&mut n).ok()? };
        Ok(n as usize)
    }

    fn current_index(&self) -> Result<usize> {
        let cur = unsafe {
            let mut p = null_mut();
            self.mgr.GetCurrentDesktop(&mut p).ok()?;
            IVirtualDesktop::from_raw(p)
        };
        let id = Self::id_of(&cur)?;
        self.index_of(&id)?.ok_or_else(|| anyhow!("current desktop not in the list"))
    }

    fn switch_to(&self, index: usize) -> Result<()> {
        let d = self.desktop_at(index)?;
        unsafe { self.mgr.SwitchDesktop(d.as_raw()).ok()? };
        Ok(())
    }

    fn create(&self) -> Result<usize> {
        unsafe {
            let mut p = null_mut();
            self.mgr.CreateDesktop(&mut p).ok()?;
            drop(IVirtualDesktop::from_raw(p));
        }
        Ok(self.count()? - 1)
    }

    fn remove(&self, index: usize) -> Result<()> {
        let all = self.desktops()?;
        if all.len() < 2 {
            bail!("the last desktop cannot be removed");
        }
        let target = all.get(index).ok_or_else(|| anyhow!("there is no desktop {}", index + 1))?;
        // Windows moves the removed desktop's windows to the fallback one.
        let fallback = if index > 0 { &all[index - 1] } else { &all[1] };
        unsafe { self.mgr.RemoveDesktop(target.as_raw(), fallback.as_raw()).ok()? };
        Ok(())
    }

    fn rename(&self, index: usize, name: &str) -> Result<()> {
        let mgr2 = self.mgr2.as_ref().ok_or_else(|| anyhow!("renaming is not available on this build"))?;
        let d = self.desktop_at(index)?;
        let h = HSTRING::from(name);
        // HSTRING is a single handle: pass it by value, keep `h` alive for the call.
        unsafe { mgr2.SetName(d.as_raw(), std::mem::transmute_copy::<HSTRING, *mut c_void>(&h)).ok()? };
        Ok(())
    }

    fn move_window(&self, hwnd: HWND, index: usize) -> Result<()> {
        let view = self.view_for(hwnd)?;
        let d = self.desktop_at(index)?;
        unsafe { self.mgr.MoveViewToDesktop(view.as_raw(), d.as_raw()).ok()? };
        Ok(())
    }

    fn window_desktop(&self, hwnd: HWND) -> Result<Option<usize>> {
        if self.is_window_pinned(hwnd).unwrap_or(false) {
            return Ok(None);
        }
        let id = unsafe { self.public.GetWindowDesktopId(hwnd)? };
        self.index_of(&id)
    }

    fn is_window_pinned(&self, hwnd: HWND) -> Result<bool> {
        let view = self.view_for(hwnd)?;
        let mut v = 0;
        unsafe { self.pinned_apps()?.IsViewPinned(view.as_raw(), &mut v).ok()? };
        Ok(v != 0)
    }

    fn set_window_pinned(&self, hwnd: HWND, pinned: bool) -> Result<()> {
        let view = self.view_for(hwnd)?;
        let apps = self.pinned_apps()?;
        unsafe {
            if pinned {
                apps.PinView(view.as_raw()).ok()?
            } else {
                apps.UnpinView(view.as_raw()).ok()?
            }
        };
        Ok(())
    }

    fn is_window_on_current(&self, hwnd: HWND) -> bool {
        unsafe { self.public.IsWindowOnCurrentVirtualDesktop(hwnd).map(|b| b.as_bool()).unwrap_or(false) }
    }
}
