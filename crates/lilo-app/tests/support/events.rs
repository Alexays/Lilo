use super::{Browser, Result, Value, WindowApp, fixture, json, loaded, menus::filled};
use crate::{payload, restore::probe};
use lilo_core::handler::tabs::format_id;
use std::cell::{Cell, RefCell};
use stitch_sdk::{Context, window::MousePhase};

/// A link to hover, and on /sound a page that plays from a click, and says so in its title.
pub const PAGE: &str = concat!(
    "<title>Rose</title><body><p>Rose</p><a style='position:fixed;inset:0' href='/to'></a><script>",
    "if(location.pathname==='/sound'){document.querySelector('a').remove();document.title='Silent';",
    "const bytes=new Uint8Array(8044),v=new DataView(bytes.buffer);",
    "[...'RIFF'].forEach((c,i)=>bytes[i]=c.charCodeAt());v.setUint32(4,8036,true);",
    "[...'WAVEfmt '].forEach((c,i)=>bytes[8+i]=c.charCodeAt());v.setUint32(16,16,true);v.setUint16(20,1,true);",
    "v.setUint16(22,1,true);v.setUint32(24,8000,true);v.setUint32(28,16000,true);v.setUint16(32,2,true);",
    "v.setUint16(34,16,true);[...'data'].forEach((c,i)=>bytes[36+i]=c.charCodeAt());v.setUint32(40,8000,true);",
    "for(let i=44;i<8044;i+=2)v.setInt16(i,i%32<16?-7000:7000,true);",
    "const sound=new Audio('data:audio/wav;base64,'+bytes.toBase64());sound.loop=true;",
    "sound.onplaying=()=>document.title='Playing';sound.onpause=()=>document.title='Paused';",
    "onclick=()=>{document.title='Clicked';sound.play().catch(e=>document.title=e.name)}}</script></body>"
);

fn text<'a>(event: &'a Value<'_>, key: &str) -> &'a str {
    event.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// What the interface hears of commands that show little else.
pub fn check(b: &Browser, app: &WindowApp) -> Result<()> {
    let context = Context::new()?;
    let observer = RefCell::new(probe::watch(&context)?);
    let hears = |name: &str, holds: &dyn Fn(&Value<'_>) -> bool| {
        probe::wait(app, &mut observer.borrow_mut(), name, holds);
    };
    let run = |action: &str, payload: &str| b.command(action, &json::parse(payload)?);
    let post = |channel, action: &str, payload: &str| {
        b.post(
            channel,
            &format!(r#"{{"action":"{action}","payload":{payload}}}"#),
        );
    };
    let first = b.active().unwrap();
    let url = fixture::serve(PAGE.as_bytes())?;
    run("createTab", &format!(r#"{{"url":"{url}"}}"#))?;
    loaded(b, app, "/", "Rose");
    let tab = b.active().unwrap();

    // The menu bar's items that open a part of the interface.
    b.choose("newTab");
    hears("openCommandBar", &|e| {
        e.get("createOnSubmit").is_some_and(Value::truthy)
    });
    b.choose("showArchivedTabs");
    hears("openCommandBar", &|e| text(e, "prefill") == "<");
    b.choose("editSpace");
    hears("openSpaceEditor", &|e| text(e, "id").len() == 36);
    for opens in [
        "openSettings",
        "openShortcuts",
        "openHistory",
        "openDownloads",
        "openAddSpaceEditor",
    ] {
        b.choose(opens);
        hears(opens, &|_| true);
    }
    b.command("address", &Value::Null)?;
    hears("toggleCommandBar", &|e| text(e, "prefill") == url);
    b.choose("recentPrevious");
    hears("tabSwitcherOpened", &|e| {
        let rows = e.get("tabs").and_then(Value::as_array).unwrap().len();
        rows > 1 && e.get("selected").and_then(Value::as_i64) == i64::try_from(rows - 1).ok()
    });

    let level = Cell::new(0.);
    let read = |e: &Value<'_>| {
        level.set(e.get("level").and_then(Value::as_f64).unwrap());
        true
    };
    b.choose("zoomIn");
    hears("zoomChanged", &read);
    let larger = level.get();
    b.command("getZoomLevels", &Value::Null)?;
    hears("zoomLevelsLoaded", &|e| {
        let levels = e.get("levels").and_then(Value::as_array).unwrap();
        levels
            .iter()
            .any(|level| text(level, "host") == "127.0.0.1")
    });
    b.choose("zoomOut");
    hears("zoomChanged", &read);
    assert!(level.get() < larger);

    let view = b.view().unwrap();
    let selected = "getSelection().selectAllChildren(document.querySelector('p'))";
    super::tools::ask(app, view, selected)?;
    b.choose("findSelection");
    hears("findInPageResult", &|e| text(e, "query") == "Rose");
    b.choose("showFindBar");
    hears("toggleFindBar", &|_| true);
    b.command("reload", &Value::Null)?;
    hears("findPageCommitted", &|_| true);
    loaded(b, app, "/", "Rose");
    let (width, height) = b.window().content_size();
    let (x, y) = (width * 0.65, height * 0.5);
    b.window()
        .dispatch_ui_mouse(b.child(), MousePhase::Move, x, y)?;
    hears("hoveredLinkChanged", &|e| text(e, "href").ends_with("/to"));

    // The tab is muted, so that nobody hears the test.
    b.command("muteTab", &payload("id", tab))?;
    run("navigate", &format!(r#"{{"url":"{url}sound"}}"#))?;
    loaded(b, app, "/sound", "Silent");
    b.window().dispatch_ui_mouse_click(b.child(), x, y)?;
    let plays = |e: &Value<'_>| {
        let tabs = e.get("tabs").and_then(Value::as_array).unwrap();
        tabs.len() == 1 && tabs[0].get("playing").is_some_and(Value::truthy)
    };
    hears("mediaActivity", &plays);
    loaded(b, app, "/sound", "Playing");
    b.command("getMediaActivity", &Value::Null)?;
    hears("mediaActivity", &plays);
    let pause = format!(r#"{{"id":"{}","action":"pause"}}"#, format_id(tab));
    run("controlMedia", &pause)?;
    loaded(b, app, "/sound", "Paused");

    // A blank tab has no address to copy and no page to search.
    b.command("createTab", &Value::Null)?;
    hears("openCommandBar", &|e| {
        e.get("selectAll").is_some_and(Value::truthy)
    });
    for copies in ["copyPageURL", "copyPageLink"] {
        b.choose(copies);
        hears("urlCopyFailed", &|_| true);
    }
    b.choose("newTab");
    hears("toggleNewTab", &|_| true);
    b.choose("findNext");
    hears("findStep", &|e| e.get("forward").is_some_and(Value::truthy));
    b.open_link(&format!("{url}link"))?;
    hears("closeCommandBarAfterNavigation", &|_| true);
    loaded(b, app, "/link", "Rose");
    b.choose("newSplitView");
    assert!(b.menu_state("closeSplitPane").unwrap().enabled);
    b.choose("closeSplitPane");
    assert!(!b.menu_state("closeSplitPane").unwrap().enabled);

    run("pageShellChanged", r#"{"open":true}"#)?;
    b.choose("closeTab");
    hears("closePageShell", &|_| true);
    run("pageShellChanged", r#"{"open":false}"#)?;
    run("peekURL", &format!(r#"{{"url":"{url}peek"}}"#))?;
    let peeks = |on| move |e: &Value<'_>| e.get("visible").is_some_and(Value::truthy) == on;
    hears("peekChanged", &peeks(true));
    b.command("closePeek", &Value::Null)?;
    hears("peekChanged", &peeks(false));
    run("showTabGlance", r#"{"tabId":"gone"}"#)?;
    hears("tabGlanceEnded", &|_| true);
    b.window().hide();
    b.window().show();
    b.window().focus();
    hears("windowFocusChanged", &|e| {
        e.get("focused").is_some_and(Value::truthy)
    });
    b.command("forceLifecycleTrim", &Value::Null)?;
    hears("settingsActionCompleted", &|e| {
        text(e, "action") == "forceLifecycleTrim"
    });

    for (order, set) in [("recent", "sidebar"), ("sidebar", "recent")] {
        post(
            "ui",
            "setControlTabOrder",
            &format!(r#"{{"order":"{set}"}}"#),
        );
        hears("shortcutsLoaded", &|e| {
            assert_ne!(text(e, "controlTabOrder"), order);
            true
        });
    }
    post("ui", "setShortcut", r#"{"id":"tab.new","combo":"⌃⌥1"}"#);
    let new_tab = |keys| move |e: &Value<'_>| text(e.get("keys").unwrap(), "tab.new") == keys;
    hears("shortcutKeys", &new_tab("⌃⌥1"));
    post("ui", "resetShortcut", r#"{"id":"tab.new"}"#);
    hears("shortcutKeys", &new_tab("⌘T"));
    post("ui", "applyShortcutPreset", r#"{"preset":"lilo"}"#);

    let made = RefCell::new(String::new());
    let named = |e: &Value<'_>| {
        text(e, "id").clone_into(&mut made.borrow_mut());
        true
    };
    b.choose("newPrivateSpace");
    hears("spaceCreated", &named);
    let shown = filled(b, "spaces").into_iter().find(|item| item.2).unwrap();
    assert!(shown.0.starts_with('🔒'), "{shown:?}");
    let space = made.take();
    run("deleteSpace", &format!(r#"{{"id":"{space}"}}"#))?;
    hears("spaceDeleted", &|e| text(e, "id") == space);
    run("createProfile", r#"{"name":"Work"}"#)?;
    hears("profileCreated", &named);
    let profile = made.take();
    run(
        "updateProfile",
        &format!(r#"{{"id":"{profile}","name":"Study"}}"#),
    )?;
    hears("profileUpdated", &|e| text(e, "name") == "Study");
    run("deleteProfile", &format!(r#"{{"id":"{profile}"}}"#))?;

    // Its space can be one of another profile than the space shown in place of the deleted one.
    b.command("switchToRecentTab", &payload("id", first))?;
    b.choose("closeOtherTabs");
    assert_eq!(b.active(), Some(first));
    Ok(())
}
