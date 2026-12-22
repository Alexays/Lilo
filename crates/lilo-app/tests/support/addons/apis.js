const show = text => chrome.action.setBadgeText({ text });
const same = (what, got, wanted) => {
  [got, wanted] = [JSON.stringify(got), JSON.stringify(wanted)];
  if (got !== wanted) throw Error(`${what}: ${got}, not ${wanted}`);
};
const holds = (what, truth) => { if (!truth) throw Error(what); };
const refuses = async (call, wanted) => {
  let error = "nothing";
  try { await call(); } catch (e) { error = e.message; }
  same("error", error, wanted);
};
/// The arguments of the next `event` that fits.
const next = (event, fits = () => true) => new Promise(done => {
  const hear = (...args) => { if (fits(...args)) { event.removeListener(hear); done(args); } };
  event.addListener(hear);
});
const pause = ms => new Promise(done => setTimeout(done, ms));

chrome.idle.onStateChanged.addListener(state => { chrome.idle.last = state; });
chrome.windows.onCreated.addListener(() => show("created"));
chrome.tabs.onZoomChange.addListener(change => { chrome.tabs.last = change; });
chrome.notifications.onClicked.addListener(() => show("clicked"));
chrome.notifications.onButtonClicked.addListener((_, at) => show("button " + at));
chrome.notifications.onClosed.addListener((_, byUser) => show("closed " + byUser));

let notice = 0;
const text = { type: "basic", iconUrl: "icon.png", title: "Old", message: "Text" };

const checks = {
  async machine() {
    const cpu = await chrome.system.cpu.getInfo();
    holds("cpu", cpu.modelName && cpu.processors.length === cpu.numOfProcessors && cpu.processors[0].usage.total > 0);
    const memory = await chrome.system.memory.getInfo();
    holds("memory", memory.availableCapacity > 0 && memory.availableCapacity < memory.capacity);
    const [display] = await chrome.system.display.getInfo();
    holds("display", display.isPrimary && display.bounds.width > 0);
    const disks = await chrome.system.storage.getInfo();
    holds("storage", disks.some(disk => disk.type === "fixed" && disk.capacity > 0));
    chrome.power.requestKeepAwake("system");
    chrome.power.releaseKeepAwake();
    same("state", await chrome.idle.queryState(60), "active");
  },
  async idle() {
    chrome.idle.setDetectionInterval(30);
    for (let i = 0; i < 100 && !chrome.idle.last; i++) await pause(20);
    same("told", chrome.idle.last, "idle");
    same("state", await chrome.idle.queryState(60), "idle");
  },
  async speech() {
    holds("voices", (await chrome.tts.getVoices()).length > 0);
    const told = [];
    await new Promise(done => chrome.tts.speak("One word", { volume: 0, rate: 4, onEvent(event) {
      told.push(event.type);
      if (["end", "error", "interrupted"].includes(event.type)) done(); } }));
    same("start", told[0], "start");
    same("end", told.at(-1), "end");
    same("speaking", await chrome.tts.isSpeaking(), false);
    chrome.tts.pause();
    const cut = new Promise(done => chrome.tts.speak("Never said", { volume: 0, onEvent: e => done(e.type) }));
    same("paused", await chrome.tts.isSpeaking(), false);
    chrome.tts.stop();
    chrome.tts.resume();
    holds("cut", ["cancelled", "interrupted"].includes(await Promise.race([cut, pause(1000).then(() => "cancelled")])));
    await refuses(() => chrome.tts.speak("x", { lang: "?" }), "Invalid lang.");
  },
  async notices() {
    same("id", await chrome.notifications.create("a", text), "a");
    same("all", await chrome.notifications.getAll(), { a: true });
    same("known", await chrome.notifications.update("a", { title: "New", contextMessage: "More" }), true);
    same("unknown", await chrome.notifications.update("b", { title: "New" }), false);
    same("level", await chrome.notifications.getPermissionLevel(), "granted");
    const closed = next(chrome.notifications.onClosed);
    same("cleared", await chrome.notifications.clear("a"), true);
    same("closed", await closed, ["a", false]);
    same("none", await chrome.notifications.getAll(), {});
    await pause(50);
  },
  async answered() {
    await chrome.notifications.create("n" + ++notice, { ...text, buttons: [{ title: "0" }, { title: "1" }] });
    return "";
  },
  async downloads(url) {
    const name = (item, suggest) => suggest({ filename: item.url.includes("own") ? "named.bin" : "" });
    chrome.downloads.onDeterminingFilename.addListener(name);
    const created = next(chrome.downloads.onCreated);
    const done = next(chrome.downloads.onChanged, delta => delta.state?.current === "complete");
    const id = await chrome.downloads.download({ url: url + "file?own", method: "POST", body: "a=b",
      headers: [{ name: "X-Asked", value: "yes" }] });
    same("created", (await created)[0].id, id);
    same("changed", (await done)[0].id, id);
    chrome.downloads.onDeterminingFilename.removeListener(name);
    const [item] = await chrome.downloads.search({ id });
    holds("name " + item.filename, item.filename.endsWith("/named.bin"));
    same("item", [item.state, item.exists, item.bytesReceived, item.incognito], ["complete", true, 5, false]);
    same("query", (await chrome.downloads.search({ query: ["named", "-other"], orderBy: ["-startTime"], limit: 1 }))[0].id, id);
    same("no match", await chrome.downloads.search({ state: "interrupted", query: ["named"] }), []);
    holds("icon", (await chrome.downloads.getFileIcon(id, { size: 16 })).startsWith("data:image/png"));
    await chrome.downloads.open(id);
    chrome.downloads.show(id);
    chrome.downloads.showDefaultFolder();
    await refuses(() => chrome.downloads.pause(id), "Download must be in progress");
    await refuses(() => chrome.downloads.resume(id), "DownloadItem.canResume must be true");
    await refuses(() => chrome.downloads.acceptDanger(id), "Download must be in progress");
    await chrome.downloads.cancel(id);
    await refuses(() => chrome.downloads.download({ url: "file:///etc/hosts" }), "blob: and file: addresses cannot be downloaded");
    const data = await chrome.downloads.download({ url: "data:text/plain,a%20b", filename: "sub/data.txt" });
    const [kept] = await chrome.downloads.search({ id: data });
    holds("kept " + kept.filename, kept.filename.endsWith("/sub/data.txt") && kept.bytesReceived === 3);
    await chrome.downloads.removeFile(data);
    await refuses(() => chrome.downloads.removeFile(data), "Download file already deleted");
    const erased = next(chrome.downloads.onErased);
    same("erased", await chrome.downloads.erase({ id: data }), [data]);
    same("told", await erased, [data]);
    await chrome.downloads.removeFile(id);
    await chrome.downloads.erase({ id });
  },
  async hidden() { await chrome.downloads.setUiOptions({ enabled: false }); },
  async shown() { await chrome.downloads.setUiOptions({ enabled: true }); },
  async identity(url) {
    const to = chrome.identity.getRedirectURL("cb") + "?code=1#state=2";
    const start = `${url}?to=${encodeURIComponent(to)}`;
    same("shown", await chrome.identity.launchWebAuthFlow({ url: start, interactive: true }), to);
    const unseen = { url: start, abortOnLoadForNonInteractive: false };
    same("unseen", await chrome.identity.launchWebAuthFlow(unseen), to);
    await refuses(() => chrome.identity.launchWebAuthFlow({ url }), "User interaction required.");
    await refuses(() => chrome.identity.launchWebAuthFlow({ url: "ftp://example.com/" }), "Invalid URL.");
    await refuses(() => chrome.identity.getAuthToken({ interactive: false }), "The user is not signed in.");
    same("user", await chrome.identity.getProfileUserInfo(), { email: "", id: "" });
  },
  async token() {
    const wanted = { token: "a/b", grantedScopes: ["one"] };
    same("token", await chrome.identity.getAuthToken({ interactive: true, scopes: ["one", "two"] }), wanted);
    const kept = { interactive: false, scopes: ["one", "two"] };
    same("kept", (await chrome.identity.getAuthToken(kept)).token, "a/b");
    await chrome.identity.removeCachedAuthToken({ token: "other" });
    same("still kept", (await chrome.identity.getAuthToken(kept)).token, "a/b");
    await chrome.identity.removeCachedAuthToken({ token: "a/b" });
    await refuses(() => chrome.identity.getAuthToken(kept), "The user is not signed in.");
    await chrome.identity.clearAllCachedAuthTokens();
  },
  async refused(url) {
    await refuses(() => chrome.identity.launchWebAuthFlow({ url, interactive: true }), "The user did not approve access.");
  },
  async id() { return chrome.runtime.id; },
  async native() {
    same("message", await chrome.runtime.sendNativeMessage("test.echo", { a: ["é"] }), { a: ["é"] });
    await refuses(() => chrome.runtime.sendNativeMessage("test.none", {}), "Specified native messaging host not found.");
    await refuses(() => chrome.runtime.sendNativeMessage("test.other", {}),
      "Access to the specified native messaging host is forbidden.");
    const port = chrome.runtime.connectNative("test.echo");
    for (const said of [1, "two", { three: null }]) {
      const heard = next(port.onMessage);
      port.postMessage(said);
      same("port", (await heard)[0], said);
    }
    port.disconnect();
    const gone = chrome.runtime.connectNative("test.none");
    await next(gone.onDisconnect);
  },
  async groups() {
    const tabs = [await chrome.tabs.create({ url: "about:blank" }), await chrome.tabs.create({ url: "about:blank" })];
    const ids = tabs.map(tab => tab.id);
    const created = next(chrome.tabGroups.onCreated);
    await pause(100);
    const group = await chrome.tabs.group({ tabIds: ids });
    same("created", (await created)[0].id, group);
    const held = await chrome.tabs.query({ groupId: group });
    same("held", held.map(tab => tab.id), ids);
    const updated = next(chrome.tabGroups.onUpdated);
    const now = await chrome.tabGroups.update(group, { title: "Work", color: "red", collapsed: true });
    same("updated", [now.title, now.color, now.collapsed], ["Work", "red", true]);
    same("told", (await updated)[0].title, "Work");
    same("found", (await chrome.tabGroups.query({ title: "W*k", color: "red" })).map(it => it.id), [group]);
    same("not found", await chrome.tabGroups.query({ title: "Wor" }), []);
    same("moved", (await chrome.tabGroups.move(group, { index: -1 })).id, group);
    same("got", (await chrome.tabGroups.get(group)).windowId, now.windowId);
    const removed = next(chrome.tabGroups.onRemoved);
    await chrome.tabs.ungroup(ids);
    same("removed", (await removed)[0].id, group);
    same("loose", (await chrome.tabs.get(ids[0])).groupId, -1);
    await chrome.tabs.remove(ids);
  },
  async zoom() {
    const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
    await chrome.tabs.setZoom(tab.id, 1.5);
    for (let i = 0; i < 100 && !chrome.tabs.last; i++) await pause(20);
    const { oldZoomFactor, newZoomFactor, tabId } = chrome.tabs.last;
    same("told", [tabId, oldZoomFactor, newZoomFactor], [tab.id, 1, 1.5]);
    same("zoom", await chrome.tabs.getZoom(tab.id), 1.5);
    await chrome.tabs.setZoom(tab.id, 0);
    same("usual", await chrome.tabs.getZoom(tab.id), 1);
    same("settings", (await chrome.tabs.getZoomSettings(tab.id)).scope, "per-origin");
  },
  async past() {
    const [shown] = await chrome.tabs.query({ active: true, currentWindow: true });
    const { id } = await chrome.tabs.create({ url: shown.url + "?closed" });
    await next(chrome.tabs.onUpdated, (at, change) => at === id && change.status === "complete");
    const changed = next(chrome.sessions.onChanged);
    await pause(100);
    await chrome.tabs.remove(id);
    await changed;
    const [last] = await chrome.sessions.getRecentlyClosed({ maxResults: 1 });
    same("closed", last.tab.url, shown.url + "?closed");
    const back = await chrome.sessions.restore(last.tab.sessionId);
    same("back", back.tab.url, last.tab.url);
    const [again] = await chrome.tabs.query({ url: "*://*/*?closed" });
    await chrome.tabs.remove(again.id);
    same("devices", await chrome.sessions.getDevices(), []);
    await refuses(() => chrome.sessions.restore("none"), "There are no recently closed sessions.");
    holds("sites", (await chrome.topSites.get()).every(site => site.url && "title" in site));
  },
  async data() {
    const { options, dataToRemove, dataRemovalPermitted } = await chrome.browsingData.settings();
    same("settings", [options.since, dataToRemove.cookies, dataRemovalPermitted.history], [0, true, true]);
    const elsewhere = { origins: ["https://nothing.example"] };
    await chrome.browsingData.remove(elsewhere, { cookies: true, localStorage: true });
    await chrome.browsingData.removeCache(elsewhere);
    await chrome.browsingData.remove({ since: Date.now() + 1e6 }, { history: true, downloads: true });
    await refuses(() => chrome.browsingData.remove(elsewhere, { history: true }),
      "At least one data type doesn't support filtering by origin.");
    await refuses(() => chrome.browsingData.removeCookies({ origins: ["nothing"] }), "'nothing' is not a valid origin.");
  },
  async window() {
    const { id } = await chrome.windows.getCurrent();
    await chrome.windows.remove(id);
    return "";
  },
};

chrome.commands.onCommand.addListener(async command => {
  const [name, arg] = command.split(" ");
  try {
    const told = await checks[name](arg);
    if (told !== "") show(told ?? name);
  } catch (error) {
    show(`${name} failed: ${error.message}`);
  }
});
show("ready");
