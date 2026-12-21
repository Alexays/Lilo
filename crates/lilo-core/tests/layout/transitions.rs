use super::{Core, Opening, check, set};
use std::path::Path;

const EDGES: [(&str, &str); 4] = [
    ("left", "tabs"),
    ("top", "tabs"),
    ("right", "page"),
    ("bottom", "page"),
];
const ADDRESSES: [Option<&str>; 4] = [None, Some("page"), Some("tabs"), Some("hidden")];

pub(super) fn exercise(dir: &Path) {
    for (edge, fallback) in EDGES {
        for choice in ADDRESSES {
            let open = || Core::open(dir, |_| {}).unwrap();
            let core = open();
            let reset = || {
                core.settings.set("tabPosition", Some(edge));
                core.settings.set("addressPlacement", choice);
            };
            let current = choice.unwrap_or(fallback);
            let change =
                |key: &str, value: &str, position: &str, address: &str, saved: Option<&str>| {
                    reset();
                    let reply = set(&core, key, value);
                    let trace = (edge, choice, key, value);
                    if (position, address) == (edge, current) {
                        assert!(reply.is_empty(), "redundant event for {trace:?}");
                    } else {
                        assert!(!reply.is_empty(), "no event for {trace:?}");
                        check(&reply, position, address);
                    }
                    core.settings.get("tabPosition", |s| {
                        assert_eq!(s, Some(position), "{trace:?}");
                    });
                    core.settings
                        .get("addressPlacement", |s| assert_eq!(s, saved, "{trace:?}"));
                };
            for (next, default) in EDGES {
                change("tabPosition", next, next, choice.unwrap_or(default), choice);
            }
            for next in ADDRESSES.into_iter().flatten() {
                change("addressPlacement", next, edge, next, Some(next));
            }
            for key in ["tabPosition", "addressPlacement"] {
                change(key, "invalid", edge, current, choice);
            }
            drop(core);
            lilo_store::drain();
            check(
                open().open_window(1, Opening::Last).unwrap().as_bytes(),
                edge,
                current,
            );
            lilo_store::drain();
        }
    }
}
