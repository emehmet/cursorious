//! An optional picture of one application's window, for applications that do
//! not describe their controls. Only that application's windows are captured,
//! never what else is on the screen. Nothing is written to disk.
use crate::{ax, stop};
use block2::RcBlock;
use objc2::{rc::Retained, AllocAnyThread};
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep};
use objc2_core_graphics::{CGImage, CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess};
use objc2_foundation::{
    ns_string, NSArray, NSDataBase64EncodingOptions, NSDictionary, NSError, NSPoint, NSRect,
    NSSize, NSUserDefaults,
};
use objc2_screen_capture_kit::{
    SCContentFilter, SCScreenshotManager, SCShareableContent, SCStreamConfiguration,
};
use std::{
    sync::mpsc::{channel, Sender},
    time::Duration,
};

/// Models shrink larger pictures, and then their coordinates no longer fit.
const MAX_SIDE: f64 = 1500.0;

pub fn enabled() -> bool {
    NSUserDefaults::standardUserDefaults().boolForKey(ns_string!("allowImages"))
}

/// The menu item. macOS asks for its own permission the first time.
pub fn toggle() {
    let on = !enabled();
    NSUserDefaults::standardUserDefaults().setBool_forKey(on, ns_string!("allowImages"));
    if on && !CGPreflightScreenCaptureAccess() {
        CGRequestScreenCaptureAccess();
    }
}

pub struct Picture {
    /// A PNG, encoded as Base64.
    pub data: String,
    /// Picture pixels per window point.
    pub scale: f64,
}

pub fn take(pid: i32, ticket: u64) -> Result<Picture, String> {
    if !enabled() {
        return Err(
            "Window pictures are switched off. The user can allow them in the Cursorious menu."
                .into(),
        );
    }
    if !CGPreflightScreenCaptureAccess() {
        return Err("Cursorious has no Screen Recording permission. The user can allow it in System Settings > Privacy & Security, then restart Cursorious.".into());
    }
    let rect = ax::window_rect(pid).ok_or_else(|| ax::no_window(pid))?;
    let others = ax::others(pid);
    let scale = (MAX_SIDE / rect.w.max(rect.h)).min(1.0);
    let (send, receive) = channel();
    let found = RcBlock::new(move |content: *mut SCShareableContent, _: *mut NSError| {
        let started = match unsafe { Retained::retain(content) } {
            Some(content) => capture(&content, pid, &others, rect, scale, send.clone()),
            None => Err("macOS did not allow the picture.".to_string()),
        };
        if let Err(e) = started {
            let _ = send.send(Err(e));
        }
    });
    unsafe { SCShareableContent::getShareableContentWithCompletionHandler(&found) };
    let data = receive
        .recv_timeout(Duration::from_secs(6))
        .map_err(|_| "The picture took too long.")??;
    if stop::count() != ticket {
        return Err("Stopped by the user.".into());
    }
    Ok(Picture { data, scale })
}

fn capture(
    content: &SCShareableContent,
    pid: i32,
    others: &[u32],
    rect: ax::Rect,
    scale: f64,
    send: Sender<Result<String, String>>,
) -> Result<(), String> {
    unsafe {
        let (x, y) = rect.center();
        let display = content
            .displays()
            .iter()
            .find(|d| {
                let f = d.frame();
                (f.origin.x..f.origin.x + f.size.width).contains(&x)
                    && (f.origin.y..f.origin.y + f.size.height).contains(&y)
            })
            .ok_or("The window is not on a display.")?;
        let app = content
            .applications()
            .iter()
            .find(|a| a.processID() == pid)
            .ok_or("The window is not on the screen.")?;
        // Another window of the same application may lie over the chosen one.
        let hidden: Vec<_> = content
            .windows()
            .iter()
            .filter(|w| others.contains(&w.windowID()))
            .collect();
        let filter = SCContentFilter::initWithDisplay_includingApplications_exceptingWindows(
            SCContentFilter::alloc(),
            &display,
            &NSArray::from_retained_slice(&[app]),
            &NSArray::from_retained_slice(&hidden),
        );
        let origin = display.frame().origin;
        let config = SCStreamConfiguration::new();
        config.setSourceRect(NSRect::new(
            NSPoint::new(rect.x - origin.x, rect.y - origin.y),
            NSSize::new(rect.w, rect.h),
        ));
        config.setWidth((rect.w * scale).round() as usize);
        config.setHeight((rect.h * scale).round() as usize);
        config.setShowsCursor(false);
        let taken = RcBlock::new(move |image: *mut CGImage, _: *mut NSError| {
            let data = image
                .as_ref()
                .and_then(encode)
                .ok_or_else(|| "macOS returned no picture.".to_string());
            let _ = send.send(data);
        });
        SCScreenshotManager::captureImageWithFilter_configuration_completionHandler(
            &filter,
            &config,
            Some(&taken),
        );
    }
    Ok(())
}

fn encode(image: &CGImage) -> Option<String> {
    let bitmap = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), image);
    let png = unsafe {
        bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }?;
    let text = png.base64EncodedStringWithOptions(NSDataBase64EncodingOptions::empty());
    Some(text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pictures_are_off_until_the_user_switches_them_on() {
        assert!(!enabled());
        assert!(take(1, stop::count()).is_err_and(|e| e.contains("switched off")));
    }
}
