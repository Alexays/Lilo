use lilo_app::{Browser, Result};
use lilo_store::tabs::Id;
use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};
use stitch_sdk::{Context, Size, ViewHandle, json::Value, window::WindowApp};

type Tab = (Id, ViewHandle, Value<'static>);

pub fn switch(browser: &Browser, app: &WindowApp, tabs: &[Tab]) -> Result<()> {
    let mut samples = [0; 60];
    for (index, sample) in samples.iter_mut().enumerate() {
        let (id, view, select) = &tabs[index % 2];
        assert_ne!(browser.active(), Some(*id));
        let start = Instant::now();
        browser.command("switchTab", select)?;
        *sample = start.elapsed().as_nanos();
        assert_eq!(browser.active(), Some(*id));
        assert_eq!(browser.view(), Some(*view));
        app.run_until(Duration::from_millis(40), || false);
    }
    samples.sort_unstable();
    writeln!(std::io::stdout(), "switch {}", samples[samples.len() / 2])?;
    Ok(())
}

pub const COLORS: &[u8] = br#"<body style="margin:0;background:red"><script>
if(location.hash==='#1') document.body.style.background='blue';
const report=()=>document.title=document.visibilityState;
document.addEventListener('visibilitychange',report); report()</script>"#;

// Decode after capture, outside the interval under test. Sample the center and
// four quadrants of the document, away from the toolbar and the sidebar.
fn color(context: &Context, dir: &Path, png: &[u8]) -> Result<&'static str> {
    std::fs::write(dir.join("frame.png"), png)?;
    let size = Size {
        width: 100,
        height: 100,
        scale: 1.0,
        insets: [0.0; 4],
    };
    let mut page = context.load_html(
        br#"<body style="margin:0"><img width=100 height=100 src="frame.png">"#,
        &dir.join("sample.html"),
        size,
    )?;
    let mut pixels = vec![0; 40000];
    page.draw_rgba(0, &mut pixels, 100, 100, 400)?;
    let pixel = |(x, y): (usize, usize)| {
        let i = (100 * y + x) * 4;
        [pixels[i], pixels[i + 1], pixels[i + 2]]
    };
    let samples = [(40, 30), (80, 30), (60, 50), (40, 75), (80, 75)].map(pixel);
    let background = pixel((10, 60));
    Ok(match samples {
        s if s.iter().all(|&[r, g, b]| r > 200 && g < 60 && b < 60) => "red",
        s if s.iter().all(|&[r, g, b]| b > 200 && r < 60 && g < 60) => "blue",
        s if s == [background; 5] => "chrome",
        _ => "other",
    })
}

pub fn present(
    browser: &Browser,
    app: &WindowApp,
    tabs: &[Tab],
    context: &Context,
    dir: &Path,
) -> Result<()> {
    let window = browser.window();
    let capture = || window.capture().ok_or("window capture unavailable");
    let check = |view: ViewHandle, color: &str, expected: &str| -> Result<()> {
        let chrome = window.ui_page_visible(browser.child())?;
        let page = view.state()?;
        let sample = (chrome, page.title(), color);
        assert_eq!(sample, (true, "visible", expected));
        Ok(())
    };
    check(tabs[1].1, color(context, dir, &capture()?)?, "blue")?;
    // One capture per switch. Repeated PNG encoding would stall the event loop.
    for index in 0..30 {
        let delay = [0, 8, 16, 32, 100][index % 5];
        let target = index % 2;
        let (id, view, _) = &tabs[target];
        let expected = ["red", "blue"][target];
        assert_ne!(browser.active(), Some(*id));
        // Row centers in the default left sidebar of a fresh profile.
        let start = Instant::now();
        window.dispatch_ui_mouse_click(browser.child(), 115.0, [96.0, 130.0][target])?;
        let wait = Duration::from_millis(delay).saturating_sub(start.elapsed());
        if !wait.is_zero() {
            app.run_until(wait, || false);
        }
        let at = start.elapsed().as_micros();
        let png = capture()?;
        let cost = start.elapsed().as_micros() - at;
        let visible = color(context, dir, &png)?;
        writeln!(
            std::io::stdout(),
            "sample {expected} {delay} {at} {cost} {visible}"
        )?;
        if delay == 100 {
            check(*view, visible, expected)?;
        }
        app.run_until(Duration::from_millis(300), || false);
        assert_eq!(browser.active(), Some(*id));
        assert_eq!(browser.view(), Some(*view));
    }
    Ok(())
}
