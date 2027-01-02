//! Multi-Desktop core: everything except the tray UI, shared with `mdesk`.

pub mod config;
pub mod desks;
pub mod desktop;
pub mod groups;
pub mod hotkey;
pub mod i18n;
pub mod icons;
pub mod recent;
pub mod run;
pub mod search;
pub mod tidy;
pub mod winutil;

/// COM on this thread, multithreaded: outgoing calls to the shell then block
/// instead of pumping messages, so the window procedure is never re-entered.
pub fn init_com() -> anyhow::Result<()> {
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    Ok(())
}
