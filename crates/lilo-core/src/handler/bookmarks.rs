//! chrome.bookmarks messages, answered in Chrome's shapes. A change reports its event as
//! `{"bookmarks":"<event name>","args":[...]}`.

use std::io;

use lilo_store::bookmarks::{Bookmarks, Imported, NOT_FOUND, Node, OTHER, PARENT_NOT_FOUND, ROOT};
use stitch_sdk::json::{self, Value};

use super::{now_ms, number, text, time};

fn error(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn id(payload: &Value<'_>, key: &str, missing: &str) -> io::Result<u64> {
    text(payload, key)
        .and_then(|id| id.parse().ok())
        .ok_or_else(|| error(missing))
}

fn found(bookmarks: &Bookmarks, id: u64) -> io::Result<&Node> {
    bookmarks.get(id).ok_or_else(|| error(NOT_FOUND))
}

/// A `BookmarkTreeNode` but its closing brace, without children.
fn head(out: &mut Vec<u8>, node: &Node, index: usize) {
    out.extend_from_slice(b"{\"id\":\"");
    json::integer(out, node.id);
    out.push(b'"');
    if let Some(parent) = node.parent {
        out.extend_from_slice(b",\"parentId\":\"");
        json::integer(out, parent);
        out.extend_from_slice(b"\",\"index\":");
        json::integer(out, index as u64);
    }
    out.extend_from_slice(b",\"title\":");
    json::string(out, &node.title);
    if let Some(url) = &node.url {
        out.extend_from_slice(b",\"url\":");
        json::string(out, url);
    }
    if let Some(added) = node.date_added {
        out.extend_from_slice(b",\"dateAdded\":");
        time(out, added);
    }
    if let (None, Some(modified)) = (&node.url, node.date_group_modified) {
        out.extend_from_slice(b",\"dateGroupModified\":");
        time(out, modified);
    }
}

fn flat(out: &mut Vec<u8>, node: &Node, index: usize) {
    head(out, node, index);
    out.push(b'}');
}

fn flats<'b>(out: &mut Vec<u8>, nodes: impl IntoIterator<Item = (&'b Node, usize)>) {
    out.push(b'[');
    for (at, (node, index)) in nodes.into_iter().enumerate() {
        if at > 0 {
            out.push(b',');
        }
        flat(out, node, index);
    }
    out.push(b']');
}

/// The node with its subtree, every folder carrying its children; on a stack of its own, however deep the tree.
fn tree(out: &mut Vec<u8>, bookmarks: &Bookmarks, top: &Node, index: usize) {
    head(out, top, index);
    if !top.is_folder() {
        out.push(b'}');
        return;
    }
    out.extend_from_slice(b",\"children\":[");
    let mut stack: Vec<(&[u64], usize)> = vec![(&top.children, 0)];
    while let Some(level) = stack.last_mut() {
        let (children, at) = (level.0, level.1);
        let Some(child) = children.get(at).and_then(|&child| bookmarks.get(child)) else {
            stack.pop();
            out.extend_from_slice(b"]}");
            continue;
        };
        level.1 += 1;
        if at > 0 {
            out.push(b',');
        }
        head(out, child, at);
        if child.is_folder() {
            out.extend_from_slice(b",\"children\":[");
            stack.push((&child.children, 0));
        } else {
            out.push(b'}');
        }
    }
}

fn event(changed: &mut Vec<u8>, name: &str, id: u64) {
    changed.extend_from_slice(b"{\"bookmarks\":\"");
    changed.extend_from_slice(name.as_bytes());
    changed.extend_from_slice(b"\",\"args\":[\"");
    json::integer(changed, id);
    changed.extend_from_slice(b"\",");
}

fn imported<'v>(node: &'v Value<'_>) -> Option<Imported<'v>> {
    Some(Imported {
        id: text(node, "id")?,
        parent: text(node, "parentId"),
        index: number(node.get("index")).unwrap_or(0),
        title: text(node, "title").unwrap_or_default(),
        url: text(node, "url"),
        date_added: number(node.get("dateAdded")),
        date_group_modified: number(node.get("dateGroupModified")),
    })
}

pub(super) fn run(
    bookmarks: &mut Bookmarks,
    action: &str,
    payload: &Value<'_>,
    out: &mut Vec<u8>,
    changed: &mut Vec<u8>,
) -> io::Result<()> {
    let now = now_ms();
    match action {
        "bookmarks.get" => {
            let ids: Vec<&str> = match payload.get("ids").and_then(Value::as_array) {
                Some(ids) => ids.iter().filter_map(Value::as_str).collect(),
                None => text(payload, "id").into_iter().collect(),
            };
            let nodes = ids
                .iter()
                .map(|id| {
                    let node = found(bookmarks, id.parse().unwrap_or(u64::MAX))?;
                    Ok((node, bookmarks.index_of(node)))
                })
                .collect::<io::Result<Vec<_>>>()?;
            flats(out, nodes);
        }
        "bookmarks.getChildren" => {
            let parent = found(bookmarks, id(payload, "id", NOT_FOUND)?)?;
            flats(
                out,
                parent
                    .children
                    .iter()
                    .filter_map(|&child| bookmarks.get(child))
                    .zip(0..),
            );
        }
        "bookmarks.getRecent" => {
            let count = number(payload.get("numberOfItems"))
                .and_then(|count| usize::try_from(count).ok())
                .filter(|&count| count > 0)
                .ok_or_else(|| error("numberOfItems cannot be less than 1."))?;
            let mut recent = Vec::new();
            bookmarks.walk(|node, index| {
                if !node.is_folder() {
                    recent.push((node, index));
                }
            });
            recent.sort_unstable_by_key(|(node, _)| {
                std::cmp::Reverse((node.date_added.unwrap_or(0), node.id))
            });
            recent.truncate(count);
            flats(out, recent);
        }
        "bookmarks.getTree" | "bookmarks.getSubTree" => {
            let top = if action == "bookmarks.getTree" {
                ROOT
            } else {
                id(payload, "id", NOT_FOUND)?
            };
            let top = found(bookmarks, top)?;
            out.push(b'[');
            tree(out, bookmarks, top, bookmarks.index_of(top));
            out.push(b']');
        }
        // Every word of `query` in the title or url, any case; `title` and `url` whole.
        "bookmarks.search" => {
            let words: Vec<String> = text(payload, "query")
                .unwrap_or_default()
                .split_whitespace()
                .map(str::to_lowercase)
                .collect();
            let (title, url) = (text(payload, "title"), text(payload, "url"));
            let mut matches = Vec::new();
            bookmarks.walk(|node, index| {
                let node_url = node.url.as_deref();
                if node.id <= OTHER
                    || title.is_some_and(|title| node.title != title)
                    || url.is_some_and(|url| Some(url) != node_url)
                {
                    return;
                }
                if !words.is_empty() {
                    let (lower_title, lower_url) = (
                        node.title.to_lowercase(),
                        node_url.unwrap_or_default().to_lowercase(),
                    );
                    if !words
                        .iter()
                        .all(|word| lower_title.contains(word) || lower_url.contains(word))
                    {
                        return;
                    }
                }
                matches.push((node, index));
            });
            flats(out, matches);
        }
        "bookmarks.create" => {
            let parent = match text(payload, "parentId") {
                Some(_) => id(payload, "parentId", PARENT_NOT_FOUND)?,
                None => OTHER,
            };
            let created = bookmarks.create(
                parent,
                number(payload.get("index")),
                text(payload, "title").unwrap_or_default(),
                text(payload, "url"),
                now,
            )?;
            let node = found(bookmarks, created)?;
            let index = bookmarks.index_of(node);
            flat(out, node, index);
            event(changed, "onCreated", created);
            flat(changed, node, index);
            changed.extend_from_slice(b"]}");
        }
        "bookmarks.move" => {
            let moving = id(payload, "id", NOT_FOUND)?;
            let parent = match text(payload, "parentId") {
                Some(_) => Some(id(payload, "parentId", PARENT_NOT_FOUND)?),
                None => None,
            };
            let moved = bookmarks.move_to(moving, parent, number(payload.get("index")), now)?;
            let node = found(bookmarks, moving)?;
            flat(out, node, bookmarks.index_of(node));
            if let Some(moved) = moved {
                event(changed, "onMoved", moving);
                changed.extend_from_slice(b"{\"parentId\":\"");
                json::integer(changed, moved.parent);
                changed.extend_from_slice(b"\",\"index\":");
                json::integer(changed, moved.index as u64);
                changed.extend_from_slice(b",\"oldParentId\":\"");
                json::integer(changed, moved.old_parent);
                changed.extend_from_slice(b"\",\"oldIndex\":");
                json::integer(changed, moved.old_index as u64);
                changed.extend_from_slice(b"}]}");
            }
        }
        "bookmarks.update" => {
            let updating = id(payload, "id", NOT_FOUND)?;
            let updated =
                bookmarks.update(updating, text(payload, "title"), text(payload, "url"))?;
            let node = found(bookmarks, updating)?;
            flat(out, node, bookmarks.index_of(node));
            if updated {
                event(changed, "onChanged", updating);
                changed.extend_from_slice(b"{\"title\":");
                json::string(changed, &node.title);
                if let Some(url) = &node.url {
                    changed.extend_from_slice(b",\"url\":");
                    json::string(changed, url);
                }
                changed.extend_from_slice(b"}]}");
            }
        }
        // The event carries the removed node with its subtree; a failed removal drops it with the reply.
        "bookmarks.remove" | "bookmarks.removeTree" => {
            let removing = id(payload, "id", NOT_FOUND)?;
            let node = found(bookmarks, removing)?;
            let index = bookmarks.index_of(node);
            event(changed, "onRemoved", removing);
            changed.extend_from_slice(b"{\"parentId\":\"");
            json::integer(changed, node.parent.unwrap_or(ROOT));
            changed.extend_from_slice(b"\",\"index\":");
            json::integer(changed, index as u64);
            changed.extend_from_slice(b",\"node\":");
            tree(changed, bookmarks, node, index);
            changed.extend_from_slice(b"}]}");
            bookmarks.remove(removing, action == "bookmarks.removeTree")?;
        }
        // The app's: the web pages bookmarked, `[[url, title]]` in url then title order, for Spotlight.
        "bookmarks.urls" => {
            let mut pages = Vec::new();
            bookmarks.walk(|node, _| {
                if let Some(url) = node
                    .url
                    .as_deref()
                    .filter(|url| url.starts_with("https://") || url.starts_with("http://"))
                {
                    pages.push((url, node.title.as_str()));
                }
            });
            pages.sort_unstable();
            out.push(b'[');
            for (at, (url, title)) in pages.into_iter().enumerate() {
                if at > 0 {
                    out.push(b',');
                }
                out.push(b'[');
                json::string(out, url);
                out.push(b',');
                json::string(out, title);
                out.push(b']');
            }
            out.push(b']');
        }
        // The app's: an older store's bookmarks, moved in once.
        "bookmarks.import" => {
            let nodes: Vec<Imported<'_>> = payload
                .get("nodes")
                .and_then(Value::as_array)
                .unwrap_or_default()
                .iter()
                .filter_map(imported)
                .collect();
            bookmarks.import(&nodes)?;
        }
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!("unknown action {action}"),
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::super::Core;
    use super::*;

    fn call(core: &Core, action: &str, payload: &str) -> String {
        let message = format!(r#"{{"action":"bookmarks.{action}","payload":{payload}}}"#);
        String::from_utf8(core.handle(message.as_bytes())).unwrap()
    }

    #[test]
    fn calls_answer_in_chromes_shapes_and_report_chromes_events() {
        let dir = std::env::temp_dir().join(format!("lilo-core-bookmarks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let changes = Arc::new(Mutex::new(Vec::new()));
        let heard = Arc::clone(&changes);
        // The save report comes from the process's one log writer, so the other tests' stores raise it too.
        let core = Core::open(&dir, move |json| {
            if !json.starts_with(br#"{"saved""#) {
                heard
                    .lock()
                    .unwrap()
                    .push(String::from_utf8(json.to_vec()).unwrap());
            }
        })
        .unwrap();

        let folder = call(&core, "create", r#"{"parentId":"1","title":"Folder"}"#);
        assert!(
            folder
                .starts_with(r#"{"id":"3","parentId":"1","index":0,"title":"Folder","dateAdded":"#)
                && folder.contains(r#","dateGroupModified":"#),
            "{folder}"
        );
        let page = call(
            &core,
            "create",
            r#"{"parentId":"3","title":"Café \"one\"","url":"https://example.com/a"}"#,
        );
        assert!(
            page.starts_with(r#"{"id":"4","parentId":"3","index":0,"title":"Café \"one\"","url":"https://example.com/a","dateAdded":"#)
                && !page.contains("dateGroupModified"),
            "{page}"
        );
        call(
            &core,
            "create",
            r#"{"title":"Other","url":"http://example.org/"}"#,
        );

        let tree = call(&core, "getTree", "{}");
        let parsed = json::parse(&tree).unwrap();
        let root = &parsed.as_array().unwrap()[0];
        assert_eq!(root.get("id").and_then(Value::as_str), Some("0"));
        assert!(root.get("parentId").is_none());
        let folders = root.get("children").and_then(Value::as_array).unwrap();
        let bar_children = folders[0]
            .get("children")
            .and_then(Value::as_array)
            .unwrap();
        let in_folder = bar_children[0]
            .get("children")
            .and_then(Value::as_array)
            .unwrap();
        assert_eq!(in_folder[0].get("id").and_then(Value::as_str), Some("4"));
        assert!(in_folder[0].get("children").is_none());
        assert_eq!(
            folders[1]
                .get("children")
                .and_then(Value::as_array)
                .map(<[_]>::len),
            Some(1)
        );
        assert!(call(&core, "getSubTree", r#"{"id":"3"}"#).starts_with(r#"[{"id":"3","#));
        assert_eq!(
            call(&core, "getChildren", r#"{"id":"1"}"#)
                .matches("\"id\"")
                .count(),
            1,
            "children come without theirs"
        );
        assert_eq!(
            call(&core, "get", r#"{"ids":["4","9"]}"#),
            r#"{"error":"Can't find bookmark for id."}"#
        );
        assert!(
            call(&core, "get", r#"{"id":"4"}"#)
                .starts_with(r#"[{"id":"4","parentId":"3","index":0,"#)
        );
        assert!(call(&core, "getRecent", r#"{"numberOfItems":1}"#).starts_with(r#"[{"id":"5","#));
        assert!(call(&core, "getRecent", r#"{"numberOfItems":0}"#).starts_with(r#"{"error""#));
        let search = |payload| {
            json::parse(&call(&core, "search", payload))
                .unwrap()
                .as_array()
                .unwrap()
                .iter()
                .map(|node| node.get("id").and_then(Value::as_str).unwrap().to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(search(r#"{"query":"CAFÉ example.com"}"#), ["4"]);
        assert_eq!(search(r#"{"query":"example"}"#), ["4", "5"]);
        assert_eq!(search(r#"{"title":"Café"}"#), Vec::<String>::new());
        assert_eq!(search(r#"{"url":"http://example.org/"}"#), ["5"]);
        assert_eq!(
            search(r#"{"query":"bookmarks"}"#),
            Vec::<String>::new(),
            "the permanent folders never match"
        );

        let moved = call(&core, "move", r#"{"id":"4","parentId":"1","index":0}"#);
        assert!(
            moved.starts_with(r#"{"id":"4","parentId":"1","index":0,"#),
            "{moved}"
        );
        assert!(call(&core, "move", r#"{"id":"4","index":1}"#).contains(r#""index":0,"#));
        assert!(
            call(&core, "update", r#"{"id":"4","title":"Renamed"}"#)
                .contains(r#""title":"Renamed""#)
        );
        call(&core, "update", r#"{"id":"4","title":"Renamed"}"#);
        assert_eq!(
            call(&core, "urls", "{}"),
            r#"[["http://example.org/","Other"],["https://example.com/a","Renamed"]]"#
        );
        assert_eq!(
            call(&core, "remove", r#"{"id":"1"}"#),
            r#"{"error":"Can't modify the root bookmark folders."}"#
        );
        call(&core, "move", r#"{"id":"4","parentId":"3"}"#);
        assert_eq!(call(&core, "removeTree", r#"{"id":"3"}"#), "");

        let changes = changes.lock().unwrap();
        let events: Vec<&str> = changes
            .iter()
            .map(|change| &change[..change.find(",\"args\"").unwrap()])
            .collect();
        assert_eq!(
            events,
            [
                r#"{"bookmarks":"onCreated""#,
                r#"{"bookmarks":"onCreated""#,
                r#"{"bookmarks":"onCreated""#,
                r#"{"bookmarks":"onMoved""#,
                r#"{"bookmarks":"onChanged""#,
                r#"{"bookmarks":"onMoved""#,
                r#"{"bookmarks":"onRemoved""#,
            ],
            "{changes:?}"
        );
        assert_eq!(
            changes[3],
            r#"{"bookmarks":"onMoved","args":["4",{"parentId":"1","index":0,"oldParentId":"3","oldIndex":0}]}"#
        );
        assert_eq!(
            changes[4],
            r#"{"bookmarks":"onChanged","args":["4",{"title":"Renamed","url":"https://example.com/a"}]}"#
        );
        let removed = json::parse(&changes[6]).unwrap();
        let info = &removed.get("args").and_then(Value::as_array).unwrap()[1];
        assert_eq!(info.get("parentId").and_then(Value::as_str), Some("1"));
        let node = info.get("node").unwrap();
        let children = node.get("children").and_then(Value::as_array).unwrap();
        assert_eq!(
            children[0].get("title").and_then(Value::as_str),
            Some("Renamed")
        );
        drop(changes);
        drop(core);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
