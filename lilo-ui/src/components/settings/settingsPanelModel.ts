// The docs site's generator (docs-site/scripts/generate.mjs) imports this file with plain Node: type-only imports, no enums.
import type {
  BridgeBrowsingDataKind,
  BridgeSitePermissionSnapshot,
  BridgeWebsiteDataSnapshot,
  BridgeZoomLevelSnapshot,
} from "../../lib/bridge/protocol";
import type { SettingsSectionId } from "../../stores/panels.svelte";

// This model is intentionally i18n-free (it's unit-tested under tsx, which can't load the
// rune-based translator). It exposes catalog KEYS; the Svelte consumers resolve them with t(),
// which keeps the labels reactive to locale changes.

interface SettingsSectionModel {
  id: SettingsSectionId;
  labelKey: string;
}

// Terminal and agents sit under their own label; advanced sits apart (after a separator): it holds
// developer tooling, not everyday settings.
export const SETTINGS_NAV_GROUPS: { id: string; labelKey?: string; sections: SettingsSectionModel[] }[] = [
  {
    id: "main",
    sections: [
      { id: "general", labelKey: "settings.sections.general" },
      { id: "appearance", labelKey: "settings.sections.appearance" },
      { id: "tabs", labelKey: "settings.sections.tabs" },
      { id: "media", labelKey: "settings.sections.media" },
      { id: "privacy", labelKey: "settings.sections.privacy" },
      { id: "extensions", labelKey: "settings.sections.extensions" },
    ],
  },
  {
    id: "tools",
    labelKey: "settings.navGroups.tools",
    sections: [
      { id: "terminal", labelKey: "settings.sections.terminal" },
      { id: "agents", labelKey: "settings.sections.agents" },
    ],
  },
  { id: "advanced", sections: [{ id: "advanced", labelKey: "settings.sections.advanced" }] },
];

export const SETTINGS_SECTIONS: SettingsSectionModel[] = SETTINGS_NAV_GROUPS.flatMap((group) => group.sections);

export type SettingId =
  | "defaultBrowser"
  | "importBrowsers"
  | "replayOnboarding"
  | "language"
  | "searchEngine"
  | "searchSuggestions"
  | "preloadTopHit"
  | "askDownloadLocation"
  | "searchEngines"
  | "downloadsFolder"
  | "autoPictureInPicture"
  | "autoplay"
  | "dockCallsInSidebar"
  | "autoDevices"
  | "deviceSetup"
  | "appUpdates"
  | "autoUpdate"
  | "shortcuts"
  | "holdToQuit"
  | "theme"
  | "tabPosition"
  | "addressPlacement"
  | "appIcon"
  | "seasonalAppIcon"
  | "hideSpaceNames"
  | "defaultZoom"
  | "minimumFontSize"
  | "fullRefreshRate"
  | "newSpace"
  | "newProfile"
  | "lifecyclePreset"
  | "singleWindow"
  | "emptyWindowOnLaunch"
  | "littleWindowHotKey"
  | "externalLinkDefault"
  | "externalLinkRules"
  | "peekPinnedTabLinks"
  | "tabGlance"
  | "meetingCard"
  | "stitchWebTabs"
  | "developMenu"
  | "contentBlocker"
  | "blockerTrackers"
  | "blockerCookieNotices"
  | "blockerBadware"
  | "blockerAnnoyances"
  | "blockerRegional"
  | "filterLists"
  | "blockerSites"
  | "blockerAllowedDomains"
  | "permissionNotifications"
  | "permissionMedia"
  | "permissionLocation"
  | "sites"
  | "httpsOnly"
  | "sendGPC"
  | "preventCrossSiteTracking"
  | "folderAutoLock"
  | "clearOnQuit"
  | "clearData"
  | "autoUpdateExtensions"
  | "checkExtensionUpdates"
  | "passwordManager"
  | "agentsEnabled"
  | "agentConversationPlacement"
  | "agentsNotifyDone"
  | "agentsProjectFolders"
  | "agentSystemPrompt"
  | "agentSystemPromptText"
  | "agentList"
  | "agentControl"
  | "agentAskBeforeActions"
  | "agentActionLog"
  | "agentBackgroundHost"
  | "agentAlwaysAllowed"
  | "agentOther"
  | "agentActivity"
  | "processManager"
  | "diagnostics"
  | "designSystem"
  | "loadUnpacked";

export interface SettingModel {
  id: SettingId;
  section: SettingsSectionId;
  /** Catalog key of the group heading the setting sits under. */
  groupKey: string;
  /** The switch this setting only means something under: shown while it is on. */
  requires?: SettingId;
}

/** A SettingsIcon glyph: a section's own, or one drawn for a navigation list. */
export type SettingsGlyph =
  | SettingsSectionId
  | "halfCircle" | "page" | "stack" | "clock" | "grid" | "globe" | "arrowOutOfBox" | "folder" | "play"
  | "tray" | "moon" | "chip" | "stopwatch" | "list" | "record" | "copy" | "refresh" | "bell" | "camera" | "location";

/** Boolean settings: stored key and the value an unset key means. */
export const SETTING_TOGGLES: Partial<Record<SettingId, { key: string; fallback: boolean }>> = {
  searchSuggestions: { key: "searchSuggestions", fallback: true },
  preloadTopHit: { key: "preloadTopHit", fallback: true },
  askDownloadLocation: { key: "askDownloadLocation", fallback: false },
  autoPictureInPicture: { key: "autoPictureInPicture", fallback: true },
  dockCallsInSidebar: { key: "dockCallsInSidebar", fallback: true },
  autoDevices: { key: "autoDeviceSwitching", fallback: false },
  singleWindow: { key: "singleWindow", fallback: false },
  holdToQuit: { key: "holdToQuit", fallback: false },
  emptyWindowOnLaunch: { key: "emptyWindowOnLaunch", fallback: false },
  littleWindowHotKey: { key: "littleWindowHotKey", fallback: true },
  peekPinnedTabLinks: { key: "peekPinnedTabLinks", fallback: true },
  tabGlance: { key: "tabGlance", fallback: true },
  meetingCard: { key: "meetingCard", fallback: false },
  seasonalAppIcon: { key: "seasonalAppIcon", fallback: true },
  hideSpaceNames: { key: "hideSpaceNames", fallback: false },
  contentBlocker: { key: "contentBlockerEnabled", fallback: true },
  blockerTrackers: { key: "blockerTrackers", fallback: true },
  blockerCookieNotices: { key: "blockerCookieNotices", fallback: true },
  blockerBadware: { key: "blockerBadware", fallback: true },
  blockerAnnoyances: { key: "blockerAnnoyances", fallback: false },
  blockerRegional: { key: "blockerRegional", fallback: true },
  httpsOnly: { key: "httpsOnly", fallback: false },
  sendGPC: { key: "sendGPC", fallback: true },
  fullRefreshRate: { key: "fullRefreshRate", fallback: true },
  preventCrossSiteTracking: { key: "preventCrossSiteTracking", fallback: true },
  clearOnQuit: { key: "clearSiteDataOnQuit", fallback: false },
  autoUpdateExtensions: { key: "autoUpdateExtensions", fallback: true },
  agentsEnabled: { key: "agentsEnabled", fallback: false },
  agentsNotifyDone: { key: "agentsNotifyDone", fallback: true },
  agentsProjectFolders: { key: "agentsProjectFolders", fallback: false },
  agentControl: { key: "agentControlEnabled", fallback: false },
  agentAskBeforeActions: { key: "agentAskBeforeActions", fallback: true },
  agentActionLog: { key: "agentActionLog", fallback: true },
  stitchWebTabs: { key: "stitchWebTabs", fallback: false },
  agentBackgroundHost: { key: "agentBackgroundHost", fallback: false },
  developMenu: { key: "showDevelopMenu", fallback: true },
};

/** Whether a boolean setting is on, read through `get(key, fallback)`. */
export function isToggleOn(id: SettingId, get: (key: string, fallback: string) => string): boolean {
  const toggle = SETTING_TOGGLES[id];
  return toggle ? get(toggle.key, String(toggle.fallback)) === "true" : false;
}

// Order is display order: groups appear in the order their first setting does.
export const SETTINGS: SettingModel[] = [
  { id: "defaultBrowser", section: "general", groupKey: "settings.groups.browser" },
  { id: "importBrowsers", section: "general", groupKey: "settings.groups.browser" },
  { id: "language", section: "general", groupKey: "settings.groups.browser" },
  { id: "externalLinkDefault", section: "general", groupKey: "settings.groups.otherAppLinks" },
  { id: "externalLinkRules", section: "general", groupKey: "settings.groups.otherAppLinks" },
  { id: "searchEngine", section: "general", groupKey: "settings.groups.search" },
  { id: "searchSuggestions", section: "general", groupKey: "settings.groups.search" },
  { id: "preloadTopHit", section: "general", groupKey: "settings.groups.search" },
  { id: "searchEngines", section: "general", groupKey: "settings.groups.search" },
  { id: "downloadsFolder", section: "general", groupKey: "settings.groups.downloads" },
  { id: "askDownloadLocation", section: "general", groupKey: "settings.groups.downloads" },
  { id: "autoPictureInPicture", section: "media", groupKey: "settings.groups.playback" },
  { id: "dockCallsInSidebar", section: "media", groupKey: "settings.groups.playback", requires: "autoPictureInPicture" },
  { id: "autoplay", section: "media", groupKey: "settings.groups.playback" },
  { id: "autoDevices", section: "media", groupKey: "settings.groups.calls" },
  { id: "deviceSetup", section: "media", groupKey: "settings.groups.calls", requires: "autoDevices" },
  { id: "appUpdates", section: "general", groupKey: "settings.groups.lilo" },
  { id: "autoUpdate", section: "general", groupKey: "settings.groups.lilo" },
  { id: "shortcuts", section: "general", groupKey: "settings.groups.lilo" },
  { id: "holdToQuit", section: "general", groupKey: "settings.groups.lilo" },
  { id: "theme", section: "appearance", groupKey: "settings.groups.theme" },
  { id: "appIcon", section: "appearance", groupKey: "settings.groups.theme" },
  { id: "seasonalAppIcon", section: "appearance", groupKey: "settings.groups.theme" },
  { id: "tabPosition", section: "appearance", groupKey: "settings.groups.tabLayout" },
  { id: "addressPlacement", section: "appearance", groupKey: "settings.groups.tabLayout" },
  { id: "hideSpaceNames", section: "appearance", groupKey: "settings.groups.tabLayout" },
  { id: "defaultZoom", section: "appearance", groupKey: "settings.groups.pages" },
  { id: "minimumFontSize", section: "appearance", groupKey: "settings.groups.pages" },
  { id: "fullRefreshRate", section: "appearance", groupKey: "settings.groups.pages" },
  { id: "newSpace", section: "tabs", groupKey: "settings.groups.spaces" },
  { id: "newProfile", section: "tabs", groupKey: "settings.groups.profiles" },
  { id: "lifecyclePreset", section: "tabs", groupKey: "settings.items.lifecyclePreset.title" },
  { id: "singleWindow", section: "tabs", groupKey: "settings.groups.tabsWindows" },
  { id: "emptyWindowOnLaunch", section: "tabs", groupKey: "settings.groups.tabsWindows" },
  { id: "littleWindowHotKey", section: "tabs", groupKey: "settings.groups.tabsWindows" },
  { id: "peekPinnedTabLinks", section: "tabs", groupKey: "settings.groups.tabsWindows" },
  { id: "tabGlance", section: "tabs", groupKey: "settings.groups.tabsWindows" },
  { id: "meetingCard", section: "tabs", groupKey: "settings.groups.tabsWindows" },
  { id: "contentBlocker", section: "privacy", groupKey: "settings.groups.contentBlocking" },
  { id: "blockerTrackers", section: "privacy", groupKey: "settings.groups.contentBlocking", requires: "contentBlocker" },
  { id: "blockerCookieNotices", section: "privacy", groupKey: "settings.groups.contentBlocking", requires: "contentBlocker" },
  { id: "blockerBadware", section: "privacy", groupKey: "settings.groups.contentBlocking", requires: "contentBlocker" },
  { id: "blockerAnnoyances", section: "privacy", groupKey: "settings.groups.contentBlocking", requires: "contentBlocker" },
  { id: "blockerRegional", section: "privacy", groupKey: "settings.groups.contentBlocking", requires: "contentBlocker" },
  { id: "filterLists", section: "privacy", groupKey: "settings.groups.blockerExceptions", requires: "contentBlocker" },
  { id: "blockerSites", section: "privacy", groupKey: "settings.groups.blockerExceptions", requires: "contentBlocker" },
  { id: "blockerAllowedDomains", section: "privacy", groupKey: "settings.groups.blockerExceptions", requires: "contentBlocker" },
  { id: "permissionNotifications", section: "privacy", groupKey: "settings.groups.sitePermissions" },
  { id: "permissionMedia", section: "privacy", groupKey: "settings.groups.sitePermissions" },
  { id: "permissionLocation", section: "privacy", groupKey: "settings.groups.sitePermissions" },
  { id: "sites", section: "privacy", groupKey: "settings.groups.sitePermissions" },
  { id: "httpsOnly", section: "privacy", groupKey: "settings.groups.protection" },
  { id: "sendGPC", section: "privacy", groupKey: "settings.groups.protection" },
  { id: "preventCrossSiteTracking", section: "privacy", groupKey: "settings.groups.protection" },
  { id: "folderAutoLock", section: "privacy", groupKey: "settings.groups.protection" },
  { id: "clearOnQuit", section: "privacy", groupKey: "settings.groups.browsingData" },
  { id: "clearData", section: "privacy", groupKey: "settings.groups.browsingData" },
  { id: "autoUpdateExtensions", section: "extensions", groupKey: "settings.groups.updates" },
  { id: "checkExtensionUpdates", section: "extensions", groupKey: "settings.groups.updates" },
  { id: "passwordManager", section: "extensions", groupKey: "settings.groups.passwords" },
  { id: "agentsEnabled", section: "agents", groupKey: "settings.groups.agentConversations" },
  { id: "agentConversationPlacement", section: "agents", groupKey: "settings.groups.agentConversations", requires: "agentsEnabled" },
  { id: "agentsNotifyDone", section: "agents", groupKey: "settings.groups.agentConversations", requires: "agentsEnabled" },
  { id: "agentsProjectFolders", section: "agents", groupKey: "settings.groups.agentConversations", requires: "agentsEnabled" },
  { id: "agentSystemPrompt", section: "agents", groupKey: "settings.groups.agentConversations", requires: "agentsEnabled" },
  { id: "agentSystemPromptText", section: "agents", groupKey: "settings.groups.agentConversations", requires: "agentsEnabled" },
  { id: "agentList", section: "agents", groupKey: "settings.groups.agentConversations", requires: "agentsEnabled" },
  { id: "agentControl", section: "agents", groupKey: "settings.groups.agentAccess" },
  { id: "agentAskBeforeActions", section: "agents", groupKey: "settings.groups.agentAccess", requires: "agentControl" },
  { id: "agentActionLog", section: "agents", groupKey: "settings.groups.agentAccess", requires: "agentControl" },
  { id: "agentBackgroundHost", section: "agents", groupKey: "settings.groups.agentAccess", requires: "agentControl" },
  { id: "agentAlwaysAllowed", section: "agents", groupKey: "settings.groups.agentAccess", requires: "agentControl" },
  { id: "agentOther", section: "agents", groupKey: "settings.groups.agentClients", requires: "agentControl" },
  { id: "agentActivity", section: "agents", groupKey: "settings.groups.agentActivity", requires: "agentControl" },
  { id: "developMenu", section: "advanced", groupKey: "settings.groups.tools" },
  { id: "processManager", section: "advanced", groupKey: "settings.groups.tools" },
  { id: "diagnostics", section: "advanced", groupKey: "settings.groups.tools" },
  { id: "designSystem", section: "advanced", groupKey: "settings.groups.tools" },
  { id: "loadUnpacked", section: "advanced", groupKey: "settings.groups.tools" },
  { id: "replayOnboarding", section: "advanced", groupKey: "settings.groups.tools" },
  { id: "stitchWebTabs", section: "advanced", groupKey: "settings.groups.webEngine" },
];

export function settingTitleKey(id: SettingId): string {
  return `settings.items.${id}.title`;
}

export function settingDescriptionKey(id: SettingId): string {
  return `settings.items.${id}.description`;
}

interface SettingsGroupModel {
  groupKey: string;
  settings: SettingId[];
}

/** A section's groups in display order; `visible` drops settings whose switch is off. */
export function sectionGroups(
  section: SettingsSectionId,
  visible: (setting: SettingModel) => boolean = () => true,
): SettingsGroupModel[] {
  const groups: SettingsGroupModel[] = [];
  for (const setting of SETTINGS) {
    if (setting.section !== section || !visible(setting)) continue;
    const group = groups.find((candidate) => candidate.groupKey === setting.groupKey);
    if (group) group.settings.push(setting.id);
    else groups.push({ groupKey: setting.groupKey, settings: [setting.id] });
  }
  return groups;
}

export function normalizeSearchText(text: string): string {
  return text.normalize("NFD").replace(/\p{Diacritic}/gu, "").toLowerCase().replace(/ß/g, "ss").replace(/ı/g, "i");
}

/** Every whitespace-separated query term must appear somewhere in the haystack. */
export function matchesSearch(haystack: string, query: string): boolean {
  const terms = normalizeSearchText(query).split(/\s+/).filter(Boolean);
  if (terms.length === 0) return false;
  const text = normalizeSearchText(haystack);
  return terms.every((term) => text.includes(term));
}

/** The text cut around each query term it contains, matched as `matchesSearch` does, so the hit can be marked. */
export function highlightSearch(text: string, query: string): { text: string; hit: boolean }[] {
  const chars = Array.from(text);
  // Folding can change the length ("ß" to "ss", "É" to "e"): each folded unit points back to its character.
  let folded = "";
  const source: number[] = [];
  chars.forEach((char, index) => {
    const part = normalizeSearchText(char);
    folded += part;
    for (let unit = 0; unit < part.length; unit++) source.push(index);
  });
  const hits = new Array<boolean>(chars.length).fill(false);
  for (const term of normalizeSearchText(query).split(/\s+/).filter(Boolean)) {
    for (let index = folded.indexOf(term); index !== -1; index = folded.indexOf(term, index + term.length)) {
      hits.fill(true, source[index], source[index + term.length - 1] + 1);
    }
  }
  const parts: { text: string; hit: boolean }[] = [];
  chars.forEach((char, index) => {
    const last = parts.at(-1);
    if (last?.hit === hits[index]) last.text += char;
    else parts.push({ text: char, hit: hits[index] });
  });
  return parts;
}

/** Settings whose title, description, group, section, or keywords match, in display order. */
export function searchSettings(query: string, resolve: (key: string) => string): SettingModel[] {
  return SETTINGS.filter((setting) => {
    const section = SETTINGS_SECTIONS.find((candidate) => candidate.id === setting.section);
    const haystack = [
      resolve(settingTitleKey(setting.id)),
      resolve(settingDescriptionKey(setting.id)),
      // Extra search terms (synonyms, the other surfaces' wording) that are never displayed.
      resolve(`settings.items.${setting.id}.keywords`),
      resolve(setting.groupKey),
      section ? resolve(section.labelKey) : "",
    ].join(" ");
    return matchesSearch(haystack, query);
  });
}

/** A rule sending links from other apps somewhere: `destination` is "little" or a Space id. */
export interface LinkRule {
  match: "host" | "contains";
  pattern: string;
  destination: string;
}

/** The `externalLinkRules` setting, a JSON array; malformed entries are dropped. */
export function parseLinkRules(stored: string): LinkRule[] {
  try {
    const parsed: unknown = JSON.parse(stored || "[]");
    if (!Array.isArray(parsed)) return [];
    return parsed.filter((entry): entry is LinkRule => {
      const rule = entry as Partial<Record<keyof LinkRule, unknown>> | null;
      return (
        (rule?.match === "host" || rule?.match === "contains") &&
        typeof rule.pattern === "string" &&
        typeof rule.destination === "string"
      );
    });
  } catch {
    return [];
  }
}

/** The sites the content blocker skips, stored as a JSON array of hosts. */
export function parseBlockerSites(stored: string): string[] {
  try {
    const parsed: unknown = JSON.parse(stored || "[]");
    return Array.isArray(parsed) ? parsed.filter((host): host is string => typeof host === "string") : [];
  } catch {
    return [];
  }
}

export function formatDownloadsFolderLabel(
  path: string | undefined,
  fallback = "Downloads",
): string {
  const trimmed = path?.trim();
  if (!trimmed) return fallback;
  const parts = trimmed.split("/").filter(Boolean);
  return parts.at(-1) ?? fallback;
}

// Rendering every row of a large store is costly: site lists show this many and count the rest.
export const SITE_ROW_LIMIT = 100;

export const BROWSING_DATA_KINDS: BridgeBrowsingDataKind[] = ["history", "cookies", "cache", "siteData"];

export interface SiteSummary {
  /** Registrable domain when WebKit reports data for it, otherwise the bare host. */
  key: string;
  permissions: BridgeSitePermissionSnapshot[];
  /** WebKit data record name to remove, when the site stores data. */
  dataName: string | null;
  dataKinds: BridgeWebsiteDataSnapshot["kinds"];
  zoomLevels: BridgeZoomLevelSnapshot[];
  /** Elements the user hid on the site's hosts. */
  hiddenElements: { host: string; selector: string }[];
}

/** A stored decision's label; an external app's type names the link scheme it covers ("external-scheme:zoommtg"). */
export function sitePermissionLabel(type: string, translate: (key: string, params?: Record<string, string | number>) => string): string {
  const scheme = type.startsWith("external-scheme:") ? type.slice("external-scheme:".length) : null;
  return scheme === null
    ? translate(`sitePermissions.${type}`)
    : translate("sitePermissions.externalScheme", { scheme: `${scheme}:` });
}

function hostOf(origin: string): string {
  try {
    return new URL(origin).hostname.toLowerCase();
  } catch {
    return origin.toLowerCase();
  }
}

/**
 * One row per site. WebKit names data records by registrable domain, so a host joins the record it falls under
 * (meet.google.com joins google.com); hosts without data group by themselves, minus a leading "www.".
 */
export function buildSites(
  permissions: BridgeSitePermissionSnapshot[],
  websiteData: BridgeWebsiteDataSnapshot[],
  zoomLevels: BridgeZoomLevelSnapshot[],
  hiddenElements: Record<string, string[]>,
): SiteSummary[] {
  const sites = new Map<string, SiteSummary>();
  const siteFor = (key: string): SiteSummary => {
    let site = sites.get(key);
    if (!site) {
      site = { key, permissions: [], dataName: null, dataKinds: [], zoomLevels: [], hiddenElements: [] };
      sites.set(key, site);
    }
    return site;
  };
  for (const record of websiteData) {
    const site = siteFor(record.name.toLowerCase());
    site.dataName = record.name;
    site.dataKinds = record.kinds;
  }
  const dataNames = new Set(sites.keys());
  const keyForHost = (host: string): string => {
    for (let suffix = host; ; ) {
      if (dataNames.has(suffix)) return suffix;
      const dot = suffix.indexOf(".");
      if (dot === -1) return host.replace(/^www\./, "");
      suffix = suffix.slice(dot + 1);
    }
  };
  for (const permission of permissions) {
    siteFor(keyForHost(hostOf(permission.origin))).permissions.push(permission);
  }
  for (const level of zoomLevels) {
    siteFor(keyForHost(level.host.toLowerCase())).zoomLevels.push(level);
  }
  for (const [host, selectors] of Object.entries(hiddenElements)) {
    const site = siteFor(keyForHost(host));
    for (const selector of selectors) site.hiddenElements.push({ host, selector });
  }
  return [...sites.values()].sort((a, b) => a.key.localeCompare(b.key));
}
