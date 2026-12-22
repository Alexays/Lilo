CREATE TABLE grdb_migrations (identifier TEXT NOT NULL PRIMARY KEY);
CREATE TABLE "zoomLevels" ("host" TEXT PRIMARY KEY NOT NULL, "zoom" DOUBLE NOT NULL DEFAULT 1.0);
CREATE TABLE "history" ("id" TEXT PRIMARY KEY NOT NULL, "url" TEXT NOT NULL, "title" TEXT NOT NULL DEFAULT '', "visitCount" INTEGER NOT NULL DEFAULT 1, "lastVisitedAt" DATETIME NOT NULL, "openedFrom" TEXT, "host" TEXT NOT NULL DEFAULT '');
CREATE UNIQUE INDEX "idx_history_url" ON "history"("url");
CREATE INDEX idx_history_visitCount_lastVisitedAt
ON history(visitCount DESC, lastVisitedAt DESC);
CREATE INDEX idx_history_lastVisitedAt ON history(lastVisitedAt DESC);
CREATE VIRTUAL TABLE historyFts USING fts5(
    url,
    title,
    content='history',
    content_rowid='rowid'
);
CREATE TRIGGER history_ai AFTER INSERT ON history BEGIN
    INSERT INTO historyFts(rowid, url, title)
    VALUES (new.rowid, new.url, new.title);
END;
CREATE TRIGGER history_ad AFTER DELETE ON history BEGIN
    INSERT INTO historyFts(historyFts, rowid, url, title)
    VALUES ('delete', old.rowid, old.url, old.title);
END;
CREATE TRIGGER history_au AFTER UPDATE ON history
WHEN old.url IS NOT new.url OR old.title IS NOT new.title
BEGIN
    INSERT INTO historyFts(historyFts, rowid, url, title)
    VALUES ('delete', old.rowid, old.url, old.title);
    INSERT INTO historyFts(rowid, url, title)
    VALUES (new.rowid, new.url, new.title);
END;
CREATE TABLE "appState" ("key" TEXT PRIMARY KEY NOT NULL, "value" TEXT NOT NULL);
CREATE TABLE "chromeBookmarks" ("id" TEXT PRIMARY KEY, "parentId" TEXT, "index_" INTEGER, "url" TEXT, "title" TEXT NOT NULL DEFAULT '', "dateAdded" INTEGER, "dateGroupModified" INTEGER);
CREATE INDEX "idx_chromeBookmarks_parentId" ON "chromeBookmarks"("parentId");
CREATE TABLE "registeredUserScripts" ("id" TEXT NOT NULL, "extensionId" TEXT NOT NULL, "matches" TEXT NOT NULL DEFAULT '[]', "excludeMatches" TEXT, "includeGlobs" TEXT, "excludeGlobs" TEXT, "js" TEXT NOT NULL DEFAULT '[]', "allFrames" BOOLEAN NOT NULL DEFAULT 0, "runAt" TEXT NOT NULL DEFAULT 'document_idle', "world" TEXT NOT NULL DEFAULT 'USER_SCRIPT', "worldId" TEXT NOT NULL DEFAULT '', PRIMARY KEY ("id", "extensionId"));
CREATE TABLE "userScriptWorldConfigs" ("extensionId" TEXT NOT NULL, "worldId" TEXT NOT NULL DEFAULT '', "csp" TEXT, "messaging" BOOLEAN NOT NULL DEFAULT 0, PRIMARY KEY ("extensionId", "worldId"));
CREATE INDEX "idx_registeredUserScripts_extensionId" ON "registeredUserScripts"("extensionId");
CREATE TABLE "downloads" ("id" INTEGER PRIMARY KEY AUTOINCREMENT, "url" TEXT NOT NULL, "filename" TEXT NOT NULL, "destinationPath" TEXT NOT NULL, "bytesReceived" INTEGER NOT NULL DEFAULT 0, "totalBytes" INTEGER NOT NULL DEFAULT -1, "state" TEXT NOT NULL DEFAULT 'inProgress', "error" TEXT, "resumeData" BLOB, "startedAt" DATETIME NOT NULL, "endedAt" DATETIME, "mimeType" TEXT, "fileMissing" BOOLEAN NOT NULL DEFAULT 0, "source" TEXT NOT NULL DEFAULT 'wk');
CREATE INDEX idx_downloads_startedAt ON downloads(startedAt);
CREATE TABLE "spaceTabStates" ("spaceId" TEXT PRIMARY KEY NOT NULL, "version" INTEGER NOT NULL, "codec" TEXT NOT NULL, "state" BLOB NOT NULL, "updatedAt" DATETIME NOT NULL);
CREATE TABLE "spaceTabStatesQuarantine" ("id" INTEGER PRIMARY KEY AUTOINCREMENT, "spaceId" TEXT NOT NULL, "version" INTEGER NOT NULL, "codec" TEXT NOT NULL, "state" BLOB NOT NULL, "updatedAt" DATETIME NOT NULL, "quarantinedAt" DATETIME NOT NULL);
CREATE TABLE "tabInteractionStates" ("tabId" TEXT PRIMARY KEY NOT NULL, "spaceId" TEXT NOT NULL, "state" BLOB NOT NULL, "updatedAt" DATETIME NOT NULL);
CREATE INDEX "idx_tabInteractionStates_spaceId" ON "tabInteractionStates"("spaceId");
CREATE TABLE "favicons" ("host" TEXT PRIMARY KEY NOT NULL, "dataURL" TEXT NOT NULL, "dominantColor" TEXT, "updatedAt" DATETIME NOT NULL);
CREATE INDEX idx_favicons_updatedAt ON favicons(updatedAt);
CREATE TABLE "extensionSettings" ("extensionId" TEXT NOT NULL, "key" TEXT NOT NULL, "value" TEXT NOT NULL, PRIMARY KEY ("extensionId", "key"));
CREATE TABLE "historyVisit" ("id" INTEGER PRIMARY KEY, "pageId" TEXT NOT NULL REFERENCES "history"("id") ON DELETE CASCADE, "visitedAt" DATETIME NOT NULL, "openedFrom" TEXT);
CREATE INDEX idx_historyVisit_visitedAt ON historyVisit(visitedAt DESC);
CREATE INDEX idx_historyVisit_pageId_visitedAt ON historyVisit(pageId, visitedAt DESC);
CREATE INDEX "idx_history_host" ON "history"("host");
CREATE TABLE "sitePermissions" ("id" TEXT PRIMARY KEY NOT NULL, "origin" TEXT NOT NULL, "type" TEXT NOT NULL, "decision" TEXT NOT NULL, "updatedAt" DATETIME NOT NULL);
CREATE UNIQUE INDEX "idx_sitePermissions_origin_type" ON "sitePermissions"("origin", "type");
CREATE INDEX "idx_sitePermissions_updatedAt" ON "sitePermissions"("updatedAt");
CREATE INDEX idx_historyVisit_terminal_visitedAt ON historyVisit(visitedAt DESC) WHERE openedFrom IS NOT NULL;
INSERT INTO grdb_migrations VALUES ('v1');
INSERT INTO grdb_migrations VALUES ('v2');
INSERT INTO grdb_migrations VALUES ('v3');
INSERT INTO grdb_migrations VALUES ('v4');
INSERT INTO grdb_migrations VALUES ('v5');
