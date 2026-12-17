//! An optional picture of one application's window, for applications that do
//! not describe their controls. Only that application's windows are captured,
//! never what else is on the screen. Nothing is written to disk. The text in it
//! is recognized by macOS itself, on this Mac.
use crate::{ax, stop, turkish};
use block2::RcBlock;
use objc2::{rc::Retained, AllocAnyThread, ClassType};
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep};
use objc2_core_foundation::{CFRetained, Type};
use objc2_core_graphics::{
    CGDataProvider, CGImage, CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess,
};
use objc2_foundation::{
    ns_string, NSArray, NSDataBase64EncodingOptions, NSDictionary, NSError, NSPoint, NSRect,
    NSSize, NSUserDefaults,
};
use objc2_screen_capture_kit::{
    SCContentFilter, SCScreenshotManager, SCShareableContent, SCStreamConfiguration,
};
use objc2_vision::{VNImageRequestHandler, VNRecognizeTextRequest, VNRequestTextRecognitionLevel};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::{
        mpsc::{channel, Sender},
        Mutex,
    },
    thread::sleep,
    time::{Duration, Instant},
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
    let (shot, scale) = shoot(pid, 1.0)?;
    let data = encode(&shot.0).ok_or("The picture could not be encoded.")?;
    if stop::count() != ticket {
        return Err("Stopped by the user.".into());
    }
    Ok(Picture { data, scale })
}

/// The texts in the window and where they are on the screen. With `settled` it
/// first waits until the window looks the same twice, at most 800 ms.
pub fn read(pid: i32, settled: bool) -> Result<Vec<(String, ax::Rect)>, String> {
    /// What was recognized last, and in which picture of which process.
    static LAST: Mutex<Option<(i32, u64, Found)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let rect = ax::window_rect(pid).ok_or_else(|| ax::no_window(pid))?;
    // Small letters are recognized better in a larger picture.
    let look = || {
        let (shot, _) = shoot(pid, 2.0)?;
        Ok::<_, String>((fingerprint(&shot.0), shot))
    };
    let (mut print, mut shot) = look()?;
    let until = Instant::now() + Duration::from_millis(800);
    while settled && Instant::now() < until {
        // Longer than the pause before a new window starts to grow.
        sleep(Duration::from_millis(100));
        let before = print;
        (print, shot) = look()?;
        if print == before {
            break;
        }
    }
    let known = last
        .as_ref()
        .is_some_and(|(p, seen, _)| *p == pid && *seen == print);
    if !known {
        let found = recognize(&shot.0).ok_or("The text could not be recognized.")?;
        *last = Some((pid, print, found));
    }
    let place = |[x, y, w, h]: [f64; 4]| ax::Rect {
        x: rect.x + x * rect.w,
        // Vision counts from the bottom.
        y: rect.y + (1.0 - y - h) * rect.h,
        w: w * rect.w,
        h: h * rect.h,
    };
    let found = last.iter().flat_map(|(_, _, found)| found);
    let mut found: Vec<_> = found.map(|(t, r)| (t.clone(), place(*r))).collect();
    // In the order people read: line by line.
    found.sort_by_key(|(_, r)| ((r.center().1 / 8.0) as i64, r.x as i64));
    Ok(found)
}

/// A finished picture does not change any more, so any thread may read it.
struct Shot(CFRetained<CGImage>);
unsafe impl Send for Shot {}

/// Takes a picture. With `zoom` 1 it has a pixel per point, unless the window is
/// large. Also returns the scale that was used.
fn shoot(pid: i32, zoom: f64) -> Result<(Shot, f64), String> {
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
    let scale = (MAX_SIDE / rect.w.max(rect.h)).min(1.0) * zoom;
    let (send, receive) = channel();
    let found = RcBlock::new(move |content: *mut SCShareableContent, _: *mut NSError| {
        let started = match unsafe { Retained::retain(content) } {
            Some(content) => capture(&content, pid, &others, (rect, scale), send.clone()),
            None => Err("macOS did not allow the picture.".to_string()),
        };
        if let Err(e) = started {
            let _ = send.send(Err(e));
        }
    });
    unsafe { SCShareableContent::getShareableContentWithCompletionHandler(&found) };
    let shot = receive
        .recv_timeout(Duration::from_secs(6))
        .map_err(|_| "The picture took too long.")??;
    Ok((shot, scale))
}

fn capture(
    content: &SCShareableContent,
    pid: i32,
    others: &[u32],
    (rect, scale): (ax::Rect, f64),
    send: Sender<Result<Shot, String>>,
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
                .map(|i| Shot(i.retain()))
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

/// Two pictures with the same number show the same thing.
fn fingerprint(image: &CGImage) -> u64 {
    let mut hasher = DefaultHasher::new();
    if let Some(data) = CGDataProvider::data(CGImage::data_provider(Some(image)).as_deref()) {
        unsafe { data.as_bytes_unchecked() }.hash(&mut hasher);
    }
    hasher.finish()
}

type Found = Vec<(String, [f64; 4])>;

fn recognize(image: &CGImage) -> Option<Found> {
    let request = VNRecognizeTextRequest::new();
    request.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
    // Names and numbers are to be read as they are written.
    request.setUsesLanguageCorrection(false);
    let mut languages = vec![ns_string!("en-US")];
    if turkish() {
        languages.push(ns_string!("tr-TR"));
    }
    request.setRecognitionLanguages(&NSArray::from_slice(&languages));
    let handler = unsafe {
        VNImageRequestHandler::initWithCGImage_options(
            VNImageRequestHandler::alloc(),
            image,
            &NSDictionary::new(),
        )
    };
    let requests = NSArray::from_slice(&[request.as_super().as_super()]);
    handler.performRequests_error(&requests).ok()?;
    let mut found = Vec::new();
    for line in request.results()?.iter() {
        if let Some(text) = line.topCandidates(1).firstObject() {
            let r = unsafe { line.boundingBox() };
            let place = [r.origin.x, r.origin.y, r.size.width, r.size.height];
            found.push((text.string().to_string(), place));
        }
    }
    Some(found)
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
