//! Hears that the computer woke up or that its network changed, so that the way to the user's other computers is looked
//! for again at once, and not only when the next try is due.

use std::{
    sync::{
        OnceLock,
        mpsc::{Sender, channel},
    },
    thread,
    time::Duration,
};

use tauri::AppHandle;

use crate::bots;

static CHANGES: OnceLock<Sender<()>> = OnceLock::new();

/// Called from any thread, and a few times in a row when a network comes up.
fn changed() {
    _ = CHANGES.get().map(|changes| changes.send(()));
}

pub fn start(app: &AppHandle) {
    let (changes, happened) = channel();
    if CHANGES.set(changes).is_err() {
        return;
    }
    let app = app.clone();
    thread::spawn(move || {
        while happened.recv().is_ok() {
            // The addresses follow a moment after the network.
            thread::sleep(Duration::from_millis(500));
            while happened.try_recv().is_ok() {}
            bots::with(&app, |bots| bots.wake());
        }
    });
    listen();
}

/// For as long as the app runs, so nothing here is ever taken back.
#[cfg(target_os = "macos")]
fn listen() {
    use std::{ffi::c_void, ptr::NonNull};

    use block2::{Block, RcBlock};
    use objc2_app_kit::{NSWorkspace, NSWorkspaceDidWakeNotification};
    use objc2_foundation::NSNotification;

    #[link(name = "Network", kind = "framework")]
    unsafe extern "C" {
        fn nw_path_monitor_create() -> *mut c_void;
        fn nw_path_monitor_set_queue(monitor: *mut c_void, queue: *mut c_void);
        fn nw_path_monitor_set_update_handler(monitor: *mut c_void, handler: &Block<dyn Fn(*mut c_void)>);
        fn nw_path_monitor_start(monitor: *mut c_void);
        fn dispatch_get_global_queue(quality: isize, flags: usize) -> *mut c_void;
    }

    let woke = RcBlock::new(|_: NonNull<NSNotification>| changed());
    let center = NSWorkspace::sharedWorkspace().notificationCenter();
    unsafe {
        center.addObserverForName_object_queue_usingBlock(Some(NSWorkspaceDidWakeNotification), None, None, &woke);
        let monitor = nw_path_monitor_create();
        nw_path_monitor_set_queue(monitor, dispatch_get_global_queue(0, 0));
        let handler: RcBlock<dyn Fn(*mut c_void)> = RcBlock::new(|_| changed());
        nw_path_monitor_set_update_handler(monitor, &handler);
        nw_path_monitor_start(monitor);
    }
}

/// For as long as the app runs, so nothing here is ever taken back.
#[cfg(windows)]
fn listen() {
    use std::{
        ffi::c_void,
        ptr::{null, null_mut},
    };

    use windows_sys::Win32::{
        NetworkManagement::IpHelper::{MIB_NOTIFICATION_TYPE, MIB_UNICASTIPADDRESS_ROW, NotifyUnicastIpAddressChange},
        Networking::WinSock::AF_UNSPEC,
        System::Power::{DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, PowerRegisterSuspendResumeNotification},
        UI::WindowsAndMessaging::{DEVICE_NOTIFY_CALLBACK, PBT_APMRESUMEAUTOMATIC},
    };

    unsafe extern "system" fn power(_: *const c_void, what: u32, _: *const c_void) -> u32 {
        if what == PBT_APMRESUMEAUTOMATIC {
            changed();
        }
        0
    }
    unsafe extern "system" fn address(_: *const c_void, _: *const MIB_UNICASTIPADDRESS_ROW, _: MIB_NOTIFICATION_TYPE) {
        changed();
    }

    // Windows may look at this again later.
    let asked = Box::leak(Box::new(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS { Callback: Some(power), Context: null_mut() }));
    let (mut on_power, mut on_address) = (null_mut(), null_mut());
    let failed = unsafe {
        [
            PowerRegisterSuspendResumeNotification(DEVICE_NOTIFY_CALLBACK, (&raw mut *asked).cast(), &mut on_power),
            NotifyUnicastIpAddressChange(AF_UNSPEC, Some(address), null(), false, &mut on_address),
        ]
    };
    if failed != [0, 0] {
        log::warn!("Windows won't say when the computer wakes up or its network changes: {failed:?}");
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn listen() {}
