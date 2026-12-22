//! What the page's requests carried, the cookies its sites get, and what the agent makes of them.
use super::{
    Action, Answer, Content, Json, ToolError, Value, Work, count, joined, number, object,
    page::{self, ANSWER, FAILURES, Request, Rule},
    pick, save, string,
    value::{self, ToJson as _},
};
use lilo_store::import::host;
use std::{path::Path, time::Duration, time::SystemTime};

/// The page's side of a fetch() from the agent's world goes out as its own: its origin, its CORS rules, its cookies.
impl Work<'_> {
    pub(super) fn fetch(&self) -> Answer {
        let call = self.call;
        let url = call.required("url")?;
        let method = call.text("method").unwrap_or("GET").to_uppercase();
        let reads = matches!(method.as_str(), "GET" | "HEAD");
        if self.personal && !reads {
            let quoted = value::text(&url.json());
            let target = format!(
                "(u => [u.href, u.origin === location.origin])(new URL({quoted}, document.baseURI))"
            );
            let target = self.page.evaluate(&target, ANSWER)?;
            let target = target.as_array().unwrap_or_default();
            let address = target.first().and_then(Value::as_str).unwrap_or(url);
            let own = target.get(1).is_some_and(Value::truthy);
            let action = Action {
                kind: "fetch",
                label: format!("{method} {address}"),
                // A DELETE, or a request handing the user's data to another origin, asks for every agent.
                sensitive: !own || method == "DELETE",
            };
            self.desk.approve(call, &action)?;
            call.check()?;
        }
        let same = ["url", "headers", "credentials", "responseType"].map(|key| (key, key));
        let mut options = pick(&call.arguments, &same);
        value::set(&mut options, "method", &method);
        let most = count(&call.arguments, "maxBytes", 1 << 20, 10 << 20).max(1);
        value::set(&mut options, "maxBytes", most);
        if let Some(body) = call
            .arguments
            .get("body")
            .filter(|b| !matches!(b, Value::Null))
        {
            let body = body
                .as_str()
                .map_or_else(|| value::text(body), str::to_owned);
            value::set(&mut options, "body", body);
        }
        if !reads && method != "OPTIONS" {
            self.sends();
        }
        let limit = call.number("timeout").unwrap_or(55.).clamp(1., 600.);
        let answer = self
            .page
            .run("request", &options, Duration::from_secs_f64(limit))?;
        Content::text(value::text(&answer))
    }

    /// The body of a finished request and whether it is base64.
    fn body(&self, request: &Request) -> Option<(String, bool)> {
        if request.ended.is_none() || request.failure.is_some() {
            return None;
        }
        let params = object! { "requestId" => &request.id };
        let mut reply = self.page.ask("Network.getResponseBody", params).ok()?;
        let encoded = reply.get("base64Encoded").is_some_and(Value::truthy);
        let Value::String(body) = page::take(&mut reply, "body") else {
            return None;
        };
        Some((body.into_owned(), encoded))
    }

    pub(super) fn requests(&self) -> Answer {
        let arguments = &self.call.arguments;
        let pattern = self.call.text("urlPattern").unwrap_or_default();
        let excluded = arguments.get("exclude").and_then(Value::as_array);
        let excluded: Vec<_> = excluded
            .unwrap_or_default()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        let excluded = |url: &str| {
            excluded
                .iter()
                .any(|part| !part.is_empty() && url.contains(part))
        };
        let mut requests = self.page.notes().requests.clone();
        requests.retain(|request| request.url.contains(pattern) && !excluded(&request.url));
        if let Some(id) = arguments
            .get("requestId")
            .filter(|id| !matches!(id, Value::Null))
        {
            let id = id.as_str().map_or_else(|| value::text(id), str::to_owned);
            let Some(request) = requests.into_iter().find(|request| request.id == id) else {
                return Content::text(format!("No request {id}"));
            };
            let mut detail = object! {
                "requestId" => &request.id, "method" => &request.method, "url" => &request.url,
                "type" => &request.kind, "status" => request.status, "mimeType" => request.mime.clone(),
                "size" => request.size, "headersMs" => request.headers_ms.map(page::rounded),
                "durationMs" => request.took_ms(), "failure" => request.failure.clone(),
            };
            if let Some((body, encoded)) = self.body(&request) {
                let body: String = body.chars().take(20_000).collect();
                value::set(&mut detail, "body", body);
                value::set(&mut detail, "base64Encoded", encoded);
            }
            return Content::text(value::text(&detail));
        }
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        let now = now.unwrap_or_default().as_secs_f64();
        let extra = requests
            .len()
            .saturating_sub(count(arguments, "limit", 50, 1000));
        let line = |request: &Request| {
            let status = match (&request.failure, request.status) {
                (Some(_), _) => "failed".to_owned(),
                (None, Some(status)) => status.to_string(),
                _ => "pending".to_owned(),
            };
            let mut details = vec![
                request.kind.clone(),
                request.mime.clone().unwrap_or_default(),
                request
                    .size
                    .map(|size| format!("{size} B"))
                    .unwrap_or_default(),
            ];
            details.retain(|detail| !detail.is_empty());
            if let Some(ms) = request.headers_ms {
                details.push(format!("response {} ms", page::rounded(ms)));
            }
            details.extend(request.failure.clone());
            details.push(request.took_ms().map_or_else(
                || {
                    format!(
                        "{} ms so far",
                        page::rounded((now - request.started) * 1000.)
                    )
                },
                |ms| format!("{ms} ms"),
            ));
            let details = details.join(", ");
            format!(
                "{} {} {status} {} ({details})",
                request.id, request.method, request.url
            )
        };
        let lines: Vec<_> = requests[extra..].iter().map(line).collect();
        joined(&lines, "No requests captured")
    }

    /// The requests the session saw, in full: one by default, every one that matches with all, as a HAR file with har.
    pub(super) fn responses(&self) -> Answer {
        let call = self.call;
        let url = call.text("url").unwrap_or_default();
        let method = call.text("method").map(str::to_uppercase);
        let id = call
            .arguments
            .get("requestId")
            .filter(|id| !matches!(id, Value::Null));
        let id = id.map(|id| id.as_str().map_or_else(|| value::text(id), str::to_owned));
        let mut requests = self.page.notes().requests.clone();
        requests.retain(|request| {
            request.url.contains(url)
                && method
                    .as_ref()
                    .is_none_or(|method| request.method == *method)
                && id.as_ref().is_none_or(|id| request.id == *id)
        });
        let har = call.flag("har");
        let all = har || call.flag("all");
        if all {
            requests.drain(..requests.len().saturating_sub(200));
        } else {
            let exact = requests
                .iter()
                .rposition(|r| !url.is_empty() && r.url == url);
            let at = exact.or_else(|| requests.len().checked_sub(1));
            requests = at.map(|at| requests.swap_remove(at)).into_iter().collect();
        }
        let Some(first) = requests.first().map(|request| request.started) else {
            return Err(ToolError::new(
                "No request matches: only requests made after the agent's first call on the tab are known, reload to capture them",
            ));
        };
        let most = if har {
            usize::MAX
        } else {
            count(
                &call.arguments,
                "max_chars",
                if all { 2000 } else { 5000 },
                usize::MAX,
            )
        };
        let bodies = call.arguments.get("responseBody").is_none_or(Value::truthy);
        let entries = requests.iter().map(|request| {
            let body = bodies.then(|| self.body(request)).flatten();
            entry(request, first, most, body)
        });
        let mut entries: Vec<_> = entries.collect();
        if !har {
            let answer = if all {
                Json::Array(entries)
            } else {
                entries.swap_remove(0)
            };
            return Content::text(value::text(&answer));
        }
        let entries: Vec<_> = entries.iter().map(har_entry).collect();
        let creator = object! { "name" => "Lilo", "version" => "1" };
        let log = object! { "version" => "1.2", "creator" => creator, "entries" => entries };
        let log = value::text(&object! { "log" => log });
        let file = save(log.as_bytes(), "network", "har")?;
        Content::text(format!("Saved the requests to {}", file.display()))
    }

    pub(super) fn mock(&self) -> Answer {
        let (call, page) = (self.call, self.page);
        match call.text("action") {
            Some("add") => {
                let keys = [
                    "urlPattern",
                    "methods",
                    "bodyPattern",
                    "bodyJson",
                    "stage",
                    "response",
                    "error",
                    "modify",
                    "delayMs",
                ];
                let fields = pick(&call.arguments, &keys.map(|key| (key, key)));
                for key in ["urlPattern", "bodyPattern"] {
                    if let Some(pattern) = string(&fields, key) {
                        let check = format!("new RegExp({}) && true", value::text(&pattern.json()));
                        if self.page.evaluate(&check, ANSWER).is_err() {
                            let error = format!("{key} is not a valid regex: {pattern}");
                            return Err(ToolError::new(error));
                        }
                    }
                }
                let error = string(&fields, "error");
                if error.is_some_and(|error| FAILURES.iter().all(|(name, _)| *name != error)) {
                    let error = "error is General, AccessControl, Cancellation or Timeout";
                    return Err(ToolError::new(error));
                }
                let path = fields.get("response").and_then(|r| string(r, "path"));
                let served = path.map(|path| self.served(path)).transpose()?;
                let mut notes = page.notes();
                let id = notes.next_rule;
                notes.next_rule += 1;
                notes.rules.push(Rule {
                    id,
                    fields,
                    served,
                    hits: 0,
                    error: None,
                });
                drop(notes);
                page.hold()?;
                Content::text(format!("Added rule {id}"))
            }
            Some("remove") => {
                let id = number(&call.arguments, "id").map(page::rounded);
                let mut notes = page.notes();
                let at = notes.rules.iter().position(|rule| Some(rule.id) == id);
                let Some(at) = at else {
                    return Err(ToolError::new(format!(
                        "No rule {}",
                        id.unwrap_or_default()
                    )));
                };
                let removed = notes.rules.remove(at).id;
                drop(notes);
                page.hold()?;
                Content::text(format!("Removed rule {removed}"))
            }
            Some("list") => {
                let rules = page.notes().rules.clone();
                let rules = rules.into_iter().map(|rule| {
                    let mut shown = rule.fields;
                    value::set(&mut shown, "id", rule.id);
                    value::set(&mut shown, "hits", rule.hits);
                    value::set(&mut shown, "lastError", rule.error);
                    shown
                });
                Content::text(value::text(&Json::Array(rules.collect())))
            }
            Some("clear") => {
                page.notes().rules.clear();
                page.hold()?;
                Content::text("Removed every rule")
            }
            _ => Err(ToolError::new("action must be add, remove, list or clear")),
        }
    }

    /// The file a rule serves, or with groups the folder holding its path's fixed part, once the user allowed it.
    fn served(&self, path: &str) -> Result<String, ToolError> {
        if !path.starts_with('/') {
            return Err(ToolError::new(format!("path must be absolute: {path}")));
        }
        let fixed = path.split('$').next().unwrap_or_default();
        let folder =
            (fixed.len() < path.len()).then(|| &fixed[..=fixed.rfind('/').unwrap_or_default()]);
        let root = folder.unwrap_or(path);
        if !Path::new(root).exists() {
            return Err(ToolError::new(format!("No file at {root}")));
        }
        self.approve_file(root)?;
        Ok(root.to_owned())
    }

    /// Only the cookies the sites of the agent's tabs get are reached.
    pub(super) fn cookies(&self) -> Answer {
        let (call, page) = (self.call, self.page);
        let mut hosts = self.desk.hosts(call);
        hosts.extend(host(&page.state()?.url));
        let domain = call.text("domain").map(bare);
        let domain_of =
            |cookie: &Json| bare(string(cookie, "domain").unwrap_or_default()).to_owned();
        let all = || {
            let mut reply = page.ask("Network.getAllCookies", object! {})?;
            let Json::Array(mut cookies) = page::take(&mut reply, "cookies") else {
                return Ok(Vec::new());
            };
            cookies.retain(|cookie| {
                let domain = domain_of(cookie);
                hosts.iter().any(|host| covers(&domain, host))
            });
            Ok::<_, ToolError>(cookies)
        };
        let action = call.text("action").unwrap_or_default();
        match action {
            "get" => {
                let site = call.text("url").and_then(host);
                let mut cookies = all()?;
                cookies.retain(|cookie| {
                    let own = domain_of(cookie);
                    site.as_ref().is_none_or(|site| covers(&own, site))
                        && domain.is_none_or(|domain| covers(domain, &own))
                });
                let shown = cookies.iter().map(|cookie| {
                    let field = |key| cookie.get(key).cloned();
                    let expires = cookie.get("expires").and_then(Value::as_f64);
                    let session = cookie.get("session").is_some_and(Value::truthy);
                    let expires = expires.filter(|at| *at >= 0. && !session);
                    object! {
                        "name" => field("name"), "value" => field("value"), "domain" => field("domain"),
                        "path" => field("path"), "expires" => expires.map(page::rounded),
                        "httpOnly" => field("httpOnly").unwrap_or(Json::Bool(false)),
                        "secure" => field("secure").unwrap_or(Json::Bool(false)),
                        "sameSite" => field("sameSite"),
                    }
                });
                Content::text(value::text(&Json::Array(shown.collect())))
            }
            "set" => self.set_cookie(),
            "delete" | "clear" => {
                let domain =
                    domain.ok_or_else(|| ToolError::new(format!("{action} needs a domain")))?;
                // "com" would take every .com cookie of the profile.
                if !domain.contains('.') && domain != "localhost" {
                    return Err(ToolError::new(format!("{domain} is not a site's domain")));
                }
                let name = call.text("name");
                if action == "delete" && name.is_none() {
                    return Err(ToolError::new("delete needs a name"));
                }
                let mut doomed = all()?;
                doomed.retain(|cookie| {
                    covers(domain, &domain_of(cookie))
                        && name.is_none_or(|name| string(cookie, "name") == Some(name))
                });
                for cookie in &doomed {
                    let keys = ["name", "domain", "path"].map(|key| (key, key));
                    page.ask("Network.deleteCookies", pick(cookie, &keys))?;
                }
                Content::text(format!("Deleted {} cookies", doomed.len()))
            }
            _ => Err(ToolError::new("action must be get, set, delete or clear")),
        }
    }

    fn set_cookie(&self) -> Answer {
        let none = Json::Null;
        let given = self.call.arguments.get("cookie").unwrap_or(&none);
        let fields = (
            string(given, "name"),
            string(given, "value"),
            string(given, "domain"),
        );
        let (Some(name), Some(content), Some(domain)) = fields else {
            return Err(ToolError::new("cookie needs name, value and domain"));
        };
        let flag = |key| given.get(key).is_some_and(Value::truthy);
        let mut cookie = object! {
            "name" => name, "value" => content, "path" => string(given, "path").unwrap_or("/"),
            "secure" => flag("secure"), "httpOnly" => flag("httpOnly"),
        };
        // An IP address takes no domain cookie: the cookie is its host's alone, as Chrome makes it.
        let numeric = domain
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'.');
        if domain.contains(':') {
            value::set(&mut cookie, "url", format!("http://[{domain}]/"));
        } else if numeric {
            value::set(&mut cookie, "url", format!("http://{domain}/"));
        } else {
            value::set(&mut cookie, "domain", domain);
        }
        if let Some(expires) = given.get("expires").filter(|at| at.as_f64().is_some()) {
            value::set(&mut cookie, "expires", expires.clone());
        }
        let same = string(given, "sameSite").unwrap_or_default().to_lowercase();
        let same = ["Lax", "Strict", "None"]
            .into_iter()
            .find(|known| known.to_lowercase() == same);
        if let Some(same) = same {
            value::set(&mut cookie, "sameSite", same);
        }
        self.page.ask("Network.setCookie", cookie)?;
        Content::text(format!("Set cookie {name} for {domain}"))
    }
}

/// A cookie's domain covers its subdomains; a leading dot changes nothing.
fn bare(domain: &str) -> &str {
    domain.strip_prefix('.').unwrap_or(domain)
}

fn covers(domain: &str, host: &str) -> bool {
    let parent = host.strip_suffix(domain);
    parent.is_some_and(|sub| sub.is_empty() || sub.ends_with('.'))
}

fn entry(request: &Request, first: f64, most: usize, body: Option<(String, bool)>) -> Json {
    let cut = |text: &str| text.chars().take(most).collect::<String>();
    let mut entry = object! {
        "requestId" => &request.id, "method" => &request.method, "url" => &request.url, "type" => &request.kind,
        "startMs" => page::rounded((request.started - first) * 1000.),
        "requestHeaders" => request.request_headers.clone().unwrap_or_else(|| object! {}),
    };
    let known = [
        ("status", request.status.json()),
        ("statusText", request.status_text.clone().json()),
        ("mimeType", request.mime.clone().json()),
        ("responseHeaders", request.response_headers.clone().json()),
        ("ttfbMs", request.headers_ms.map(page::rounded).json()),
        ("durationMs", request.took_ms().json()),
        ("size", request.size.json()),
        ("failure", request.failure.clone().json()),
        ("requestBody", request.body.as_deref().map(cut).json()),
    ];
    for (key, item) in known {
        if item != Json::Null {
            value::set(&mut entry, key, item);
        }
    }
    if let Some((body, encoded)) = body {
        let key = if encoded { "bodyBase64" } else { "body" };
        let shown = cut(&body);
        if shown.len() < body.len() {
            value::set(&mut entry, "bodyTruncated", true);
        }
        value::set(&mut entry, key, shown);
    }
    entry
}

fn har_entry(entry: &Json) -> Json {
    let field = |key| entry.get(key).cloned();
    let text = |key| field(key).unwrap_or_else(|| "".json());
    let zero = |key| field(key).unwrap_or(Json::Int(0));
    let headers = |key| {
        let headers = entry
            .get(key)
            .and_then(Value::as_object)
            .unwrap_or_default();
        let header = |(name, value): &(std::borrow::Cow<'_, str>, Json)| object! { "name" => name.as_ref(), "value" => value.clone() };
        headers.iter().map(header).collect::<Vec<_>>()
    };
    let body = field("requestBody").map_or_else(|| object! {}, |body| object! { "text" => body });
    let encoded = field("bodyBase64").is_some();
    let content = object! {
        "mimeType" => text("mimeType"),
        "text" => text(if encoded { "bodyBase64" } else { "body" }),
        "encoding" => if encoded { "base64" } else { "" },
    };
    object! {
        "startedDateTime" => "", "time" => zero("durationMs"),
        "request" => object! {
            "method" => text("method"), "url" => text("url"),
            "headers" => headers("requestHeaders"), "postData" => body,
        },
        "response" => object! {
            "status" => zero("status"), "statusText" => text("statusText"),
            "headers" => headers("responseHeaders"), "content" => content,
        },
        "timings" => object! { "wait" => zero("ttfbMs") },
    }
}
