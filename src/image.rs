//! An optional picture of one application's window, for applications that do
//! not describe their controls. Only that application's windows are captured,
//! never what else is on the screen. Nothing is written to disk. The text in it
//! is recognized by macOS itself, on this Mac.
use crate::{ax, stop, turkish};
use block2::RcBlock;
use objc2::{rc::Retained, AllocAnyThread, ClassType};
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep};
use objc2_core_foundation::{CFRetained, CGPoint, CGRect, CGSize, Type};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapContextCreateImage, CGColorSpace, CGContext, CGDataProvider,
    CGImage, CGImageAlphaInfo, CGInterpolationQuality, CGPreflightScreenCaptureAccess,
    CGRequestScreenCaptureAccess,
};
use objc2_foundation::{
    ns_string, NSArray, NSData, NSDataBase64DecodingOptions, NSDataBase64EncodingOptions,
    NSDictionary, NSError, NSPoint, NSRect, NSSize, NSString, NSUserDefaults,
};
use objc2_screen_capture_kit::{
    SCContentFilter, SCScreenshotManager, SCShareableContent, SCStreamConfiguration,
};
use objc2_vision::{VNImageRequestHandler, VNRecognizeTextRequest, VNRequestTextRecognitionLevel};
use serde::Deserialize;
use serde_json::{json, Value};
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
/// Pixels for each point of a part. A screen has two, and more only makes them larger.
const LARGEST: f64 = 4.0;
/// For tabs of Chrome too.
pub const SWITCHED_OFF: &str =
    "Window pictures are switched off. The user can allow them in the Cursorious menu.";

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

/// What the agent wants to see.
#[derive(Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(
    untagged,
    expecting = "\"image\" is true, or [x, y, width, height] for a part of it"
)]
pub enum Want {
    Whole(bool),
    /// From the top left corner of the window or page, in points.
    Part(Part),
}
type Part = [f64; 4];
impl Default for Want {
    fn default() -> Self {
        Want::Whole(false)
    }
}
impl Want {
    pub fn is_any(self) -> bool {
        self != Want::Whole(false)
    }
    fn part(self) -> Option<Part> {
        match self {
            Want::Whole(_) => None,
            Want::Part(part) => Some(part),
        }
    }
}

pub struct Picture {
    /// A PNG, encoded as Base64.
    pub data: String,
    /// Picture pixels per point of the window or page.
    pub scale: f64,
    /// Where the part begins, in points.
    pub from: Option<[f64; 2]>,
}

/// Puts it into the answer, or why there is none. `effect` shows the user that the
/// agent has got one.
pub fn put(result: &mut Value, picture: Result<Picture, String>, effect: impl FnOnce()) {
    match picture {
        Ok(picture) => {
            effect();
            result["image"] = json!(picture.data);
            result["image_scale"] = json!(picture.scale);
            if let Some(from) = picture.from {
                result["image_from"] = json!(from);
            }
        }
        Err(e) => result["image_error"] = json!(e),
    }
}

/// `pages`: only these parts of the screen may be seen, and no other window.
pub fn take(
    pid: i32,
    ticket: u64,
    pages: Option<&[ax::Rect]>,
    want: Want,
) -> Result<Picture, String> {
    if pages.is_some() {
        tells_windows_apart(objc2::available!(macos = 14.2))?;
    }
    let part_of_it = want.part();
    // All that the screen has of it.
    let zoom = match (part_of_it, ax::window_rect(pid)) {
        (Some(_), Some(window)) => 2.0 / fit(&window),
        _ => 1.0,
    };
    let (mut shot, mut scale) = shoot(pid, zoom, pages.is_some())?;
    if let Some(pages) = pages {
        let window = ax::window_rect(pid).ok_or_else(|| ax::no_window(pid))?;
        let parts: Vec<ax::Rect> = pages.iter().map(|r| part(r, &window, scale)).collect();
        shot = Shot(only(&shot.0, &parts).ok_or("The picture could not be painted over.")?);
    }
    let mut from = None;
    if let Some(part) = part_of_it {
        let (image, new, begins) = enlarged(&shot.0, scale, part)?;
        (shot, scale, from) = (Shot(image), new, Some(begins));
    }
    let data = encode(&shot.0).ok_or("The picture could not be encoded.")?;
    if stop::count() != ticket {
        return Err("Stopped by the user.".into());
    }
    Ok(Picture { data, scale, from })
}
/// What makes a large window as small as a picture may be.
fn fit(window: &ax::Rect) -> f64 {
    (MAX_SIDE / window.w.max(window.h)).min(1.0)
}

/// A part of a picture that has `scale` pixels for each point, made larger. Gives how many
/// it has then, and where it begins, in points.
fn enlarged(
    image: &CGImage,
    scale: f64,
    [x, y, w, h]: Part,
) -> Result<(CFRetained<CGImage>, f64, [f64; 2]), String> {
    let most = (
        CGImage::width(Some(image)) as f64,
        CGImage::height(Some(image)) as f64,
    );
    let (left, top) = ((x * scale).floor().max(0.0), (y * scale).floor().max(0.0));
    let (width, height) = (
        ((x + w) * scale).ceil().min(most.0) - left,
        ((y + h) * scale).ceil().min(most.1) - top,
    );
    if !(w > 0.0 && h > 0.0 && width >= 1.0 && height >= 1.0) {
        return Err("This part is outside of the window or page. It is [x, y, width, height] in points, from the top left corner.".into());
    }
    let rect = CGRect::new(CGPoint::new(left, top), CGSize::new(width, height));
    let part = CGImage::with_image_in_rect(Some(image), rect);
    let (width, height) = (width / scale, height / scale);
    let new = (MAX_SIDE / width.max(height)).min(LARGEST);
    let part = part.and_then(|part| resized(&part, width * new, height * new));
    let part = part.ok_or("The part could not be cut out of the picture.")?;
    Ok((part, new, [left / scale, top / scale]))
}

/// From a PNG the extension has taken of a tab. `size`: of the page, in points. It becomes
/// as large as one of a window.
pub fn of_tab(png: &str, size: [i64; 2], want: Want) -> Result<Picture, String> {
    let unclear = "The picture from Chrome cannot be read.";
    let image = decode(png).ok_or(unclear)?;
    let [w, h] = size.map(|side| side as f64);
    if w < 1.0 || h < 1.0 {
        return Err(unclear.into());
    }
    let taken = CGImage::width(Some(&image)) as f64 / w;
    let (image, scale, from) = match want.part() {
        Some(part) => {
            let (image, scale, from) = enlarged(&image, taken, part)?;
            (image, scale, Some(from))
        }
        None => {
            let scale = (MAX_SIDE / w.max(h)).min(1.0).min(taken);
            let image = resized(&image, w * scale, h * scale).ok_or(unclear)?;
            (image, scale, None)
        }
    };
    let data = encode(&image).ok_or("The picture could not be encoded.")?;
    Ok(Picture { data, scale, from })
}
fn decode(png: &str) -> Option<CFRetained<CGImage>> {
    let data = NSData::initWithBase64EncodedString_options(
        NSData::alloc(),
        &NSString::from_str(png),
        NSDataBase64DecodingOptions::empty(),
    )?;
    let image = NSBitmapImageRep::imageRepWithData(&data)?.CGImage()?;
    Some(Type::retain(&*image))
}
fn resized(image: &CGImage, w: f64, h: f64) -> Option<CFRetained<CGImage>> {
    let (w, h) = (w.round().max(1.0), h.round().max(1.0));
    let space = CGColorSpace::new_device_rgb()?;
    let alpha = CGImageAlphaInfo::PremultipliedLast.0;
    let (columns, rows) = (w as usize, h as usize);
    let context = unsafe {
        CGBitmapContextCreate(
            std::ptr::null_mut(),
            columns,
            rows,
            8,
            0,
            Some(&space),
            alpha,
        )
    }?;
    CGContext::set_interpolation_quality(Some(&context), CGInterpolationQuality::High);
    let whole = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(w, h));
    CGContext::draw_image(Some(&context), whole, Some(image));
    CGBitmapContextCreateImage(Some(&context))
}

/// Before macOS 14.2 the previews and bubbles of a window cannot be left out.
fn tells_windows_apart(is_new: bool) -> Result<(), String> {
    match is_new {
        true => Ok(()),
        false => Err("A picture of Chrome needs macOS 14.2 or later, as what lies over the page cannot be left out before. Read the window without a picture.".into()),
    }
}

/// Where a part of the screen is in the picture of a window, in its pixels. One that
/// it covers only partly does not count.
fn part(rect: &ax::Rect, window: &ax::Rect, scale: f64) -> ax::Rect {
    let (x, y) = (
        ((rect.x - window.x) * scale).ceil(),
        ((rect.y - window.y) * scale).ceil(),
    );
    ax::Rect {
        x,
        y,
        w: (((rect.x + rect.w - window.x) * scale).floor() - x).max(0.0),
        h: (((rect.y + rect.h - window.y) * scale).floor() - y).max(0.0),
    }
}

/// The picture with everything painted over but these parts. It keeps its size, so
/// that points in it stay right.
fn only(image: &CGImage, parts: &[ax::Rect]) -> Option<CFRetained<CGImage>> {
    let (w, h) = (CGImage::width(Some(image)), CGImage::height(Some(image)));
    let space = CGColorSpace::new_device_rgb()?;
    let alpha = CGImageAlphaInfo::PremultipliedLast.0;
    let context =
        unsafe { CGBitmapContextCreate(std::ptr::null_mut(), w, h, 8, 0, Some(&space), alpha) }?;
    let whole = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(w as f64, h as f64));
    CGContext::set_gray_fill_color(Some(&context), 0.5, 1.0);
    CGContext::fill_rect(Some(&context), whole);
    for r in parts.iter().filter(|r| r.w > 0.0 && r.h > 0.0) {
        // It counts from the bottom.
        let origin = CGPoint::new(r.x, h as f64 - r.y - r.h);
        CGContext::save_g_state(Some(&context));
        CGContext::clip_to_rect(Some(&context), CGRect::new(origin, CGSize::new(r.w, r.h)));
        CGContext::draw_image(Some(&context), whole, Some(image));
        CGContext::restore_g_state(Some(&context));
    }
    CGBitmapContextCreateImage(Some(&context))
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
        let (shot, _) = shoot(pid, 2.0, false)?;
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
/// large. Also returns the scale that was used. `alone`: no other window of the
/// application may be in it, such as a preview of a tab.
fn shoot(pid: i32, zoom: f64, alone: bool) -> Result<(Shot, f64), String> {
    if !enabled() {
        return Err(SWITCHED_OFF.into());
    }
    if !CGPreflightScreenCaptureAccess() {
        return Err("Cursorious has no Screen Recording permission. The user can allow it in System Settings > Privacy & Security, then restart Cursorious.".into());
    }
    let rect = ax::window_rect(pid).ok_or_else(|| ax::no_window(pid))?;
    let number = alone.then(|| ax::window_number(pid)).flatten();
    if alone && number.is_none() {
        return Err(ax::no_window(pid));
    }
    let others = match alone {
        true => vec![],
        false => ax::others(pid),
    };
    let scale = fit(&rect) * zoom;
    let (send, receive) = channel();
    let found = RcBlock::new(move |content: *mut SCShareableContent, _: *mut NSError| {
        let started = match unsafe { Retained::retain(content) } {
            Some(content) => capture(
                &content,
                pid,
                (number, &others),
                (rect, scale),
                send.clone(),
            ),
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
    // Only this window, or all but these.
    (number, others): (Option<u32>, &[u32]),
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
        let filter = match number {
            None => SCContentFilter::initWithDisplay_includingApplications_exceptingWindows(
                SCContentFilter::alloc(),
                &display,
                &NSArray::from_retained_slice(&[app]),
                &NSArray::from_retained_slice(&hidden),
            ),
            Some(number) => {
                let windows = content.windows();
                let window = windows.iter().find(|w| w.windowID() == number);
                let window = window.ok_or("The window is not on the screen.")?;
                SCContentFilter::initWithDisplay_includingWindows(
                    SCContentFilter::alloc(),
                    &display,
                    &NSArray::from_retained_slice(&[window]),
                )
            }
        };
        let origin = display.frame().origin;
        let config = SCStreamConfiguration::new();
        if number.is_some() {
            // Its bubbles and previews are windows that belong to it. `take` has made
            // sure that this is there.
            config.setIncludeChildWindows(false);
        }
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
        assert!(take(1, stop::count(), None, Want::Whole(true)).is_err_and(|e| e == SWITCHED_OFF));
    }

    #[test]
    fn only_a_picture_that_the_agent_gets_has_an_effect() {
        let told = |picture| {
            let (mut result, mut effects) = (json!({}), 0);
            put(&mut result, picture, || effects += 1);
            (result, effects)
        };
        let picture = Picture {
            data: "iVBOR".into(),
            scale: 0.5,
            from: None,
        };
        let answer = json!({"image": "iVBOR", "image_scale": 0.5});
        assert_eq!(told(Ok(picture)), (answer, 1));
        let refused = json!({"image_error": SWITCHED_OFF});
        assert_eq!(told(Err(SWITCHED_OFF.into())), (refused, 0));
    }

    /// A picture whose every pixel tells where it is.
    fn sample(w: usize, h: usize) -> CFRetained<CGImage> {
        let space = CGColorSpace::new_device_rgb().unwrap();
        let mut data: Vec<u8> = (0..w * h)
            .flat_map(|i| [(i % w) as u8, (i / w) as u8, 200, 255])
            .collect();
        let alpha = CGImageAlphaInfo::PremultipliedLast.0;
        let context = unsafe {
            CGBitmapContextCreate(
                data.as_mut_ptr().cast(),
                w,
                h,
                8,
                w * 4,
                Some(&space),
                alpha,
            )
        };
        CGBitmapContextCreateImage(context.as_deref()).unwrap()
    }
    fn pixels(image: &CGImage) -> Vec<[u8; 4]> {
        let data = CGDataProvider::data(CGImage::data_provider(Some(image)).as_deref()).unwrap();
        let bytes = unsafe { data.as_bytes_unchecked() };
        let (w, row) = (
            CGImage::width(Some(image)),
            CGImage::bytes_per_row(Some(image)),
        );
        let rows = bytes.chunks(row).map(|r| &r[..w * 4]);
        rows.flat_map(|r| r.chunks(4).map(|p| p.try_into().unwrap()))
            .collect()
    }
    #[test]
    fn a_picture_of_a_tab_has_a_pixel_for_each_point() {
        // The screen has two pixels for one point, and a large page is made smaller.
        for (pixels, points, wanted, scale) in [
            ((180, 120), [90, 60], (90, 60), 1.0),
            ((90, 60), [90, 60], (90, 60), 1.0),
            ((400, 300), [3000, 2250], (400, 300), 400.0 / 3000.0),
            ((3200, 20), [2000, 12], (1500, 9), 0.75),
        ] {
            let sent = encode(&sample(pixels.0, pixels.1)).unwrap();
            let picture = of_tab(&sent, points, Want::Whole(true)).unwrap();
            assert_eq!(picture.scale, scale);
            let found = decode(&picture.data).unwrap();
            let size = (CGImage::width(Some(&found)), CGImage::height(Some(&found)));
            assert_eq!(size, wanted);
        }
        for (sent, points) in [
            ("", [90, 60]),
            ("bm90IGEgcGljdHVyZQ==", [90, 60]),
            ("%", [90, 60]),
        ] {
            assert!(of_tab(sent, points, Want::Whole(true)).is_err());
        }
        assert!(of_tab(&encode(&sample(9, 9)).unwrap(), [0, 0], Want::Whole(true)).is_err());
    }

    #[test]
    fn a_part_is_cut_out_and_made_larger() {
        // Two pixels for one point.
        let sent = encode(&sample(200, 120)).unwrap();
        let look = |part| of_tab(&sent, [100, 60], Want::Part(part));
        let size = |picture: &Picture| {
            let image = decode(&picture.data).unwrap();
            let middle = pixels(&image)[CGImage::width(Some(&image)) / 2];
            let size = (CGImage::width(Some(&image)), CGImage::height(Some(&image)));
            (size, middle)
        };
        let picture = look([20.0, 10.0, 30.0, 20.0]).unwrap();
        assert_eq!((picture.scale, picture.from), (4.0, Some([20.0, 10.0])));
        let ((w, h), top) = size(&picture);
        assert_eq!((w, h), (120, 80));
        // The middle of its upper edge is at (35, 10).
        assert!(
            top[0].abs_diff(70) <= 1 && top[1].abs_diff(20) <= 1,
            "{top:?}"
        );
        // What is outside is left out.
        let picture = look([90.0, -5.0, 100.0, 15.0]).unwrap();
        assert_eq!(
            (size(&picture).0, picture.from),
            ((40, 40), Some([90.0, 0.0]))
        );
        for part in [
            [100.0, 0.0, 5.0, 5.0],
            [-9.0, 0.0, 5.0, 5.0],
            [5.0, 5.0, 0.0, 5.0],
            [5.0, 5.0, 5.0, -5.0],
        ] {
            assert!(look(part).is_err_and(|e| e.contains("outside")), "{part:?}");
        }
        // A large one is no larger than any other picture.
        let wide = encode(&sample(4000, 10)).unwrap();
        let picture = of_tab(&wide, [2000, 5], Want::Part([0.0, 0.0, 2000.0, 5.0])).unwrap();
        assert_eq!((picture.scale, size(&picture).0 .0), (0.75, 1500));
        let want = |v: Value| serde_json::from_value::<Want>(v);
        assert_eq!(
            want(json!([1, 2, 3, 4])).unwrap(),
            Want::Part([1.0, 2.0, 3.0, 4.0])
        );
        assert!(want(json!(true)).unwrap().is_any() && !want(json!(false)).unwrap().is_any());
        assert!(want(json!([1, 2]))
            .unwrap_err()
            .to_string()
            .contains("[x, y, width, height]"));
    }

    #[test]
    fn everything_but_the_pages_is_painted_over() {
        let (w, h) = (80, 60);
        let whole = sample(w, h);
        assert_eq!(pixels(&whole)[w * 7 + 5], [5, 7, 200, 255]);
        // Two pages side by side, below the tabs and the bars.
        let parts = [(0.0, 20.0, 30.0, 40.0), (40.0, 20.0, 100.0, 30.0)];
        let parts = parts.map(|(x, y, w, h)| ax::Rect { x, y, w, h });
        let painted = only(&whole, &parts).unwrap();
        let size = (
            CGImage::width(Some(&painted)),
            CGImage::height(Some(&painted)),
        );
        assert_eq!(size, (w, h));
        for (i, pixel) in pixels(&painted).into_iter().enumerate() {
            let (x, y) = (i % w, i / w);
            let is_page = y >= 20 && (x < 30 || x >= 40 && y < 50);
            match is_page {
                true => assert_eq!(pixel, [x as u8, y as u8, 200, 255], "{x} {y}"),
                false => assert!(pixel[0] == pixel[2] && pixel[3] == 255, "{x} {y} {pixel:?}"),
            }
        }
        let nothing = pixels(&only(&whole, &[]).unwrap());
        assert!(nothing.iter().all(|p| *p == nothing[0]));
        // Half a pixel at the edge of a page also shows what is beside it.
        let window = ax::Rect {
            x: 10.0,
            y: 10.0,
            w: 200.0,
            h: 200.0,
        };
        let page = ax::Rect {
            x: 10.0,
            y: 31.0,
            w: 200.0,
            h: 100.0,
        };
        let page = part(&page, &window, 0.5);
        assert_eq!((page.x, page.y, page.w, page.h), (0.0, 11.0, 100.0, 49.0));
    }
    #[test]
    fn chrome_is_not_pictured_where_its_previews_cannot_be_left_out() {
        assert!(tells_windows_apart(true).is_ok());
        assert!(tells_windows_apart(false)
            .unwrap_err()
            .contains("macOS 14.2"));
    }
}
