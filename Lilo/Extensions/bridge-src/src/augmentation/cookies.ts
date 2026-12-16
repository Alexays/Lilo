// chrome.cookies on the profile's cookies, which Lilo reads from its Stitch session: get, getAll, set and remove replace
// WebKit's, and onChanged hears the session's changes. storeId comes from WebKit's store list, as getAllCookieStores.
// SW-safe: no window/document/webkit.
import { gapListenerReported, resolvingEvent } from '../shared/gap-event.ts';
import { gapCall } from '../shared/ipc.ts';
import { bridgeChrome, callbackify } from '../shared/callbackify.ts';
import { tabPositions } from './tabGroups.ts';

interface CookieChangeInfo {
  cookie: Record<string, unknown>;
  removed: boolean;
  cause: string;
}

let storeId: Promise<string | undefined> | undefined;

function cookieStoreId(): Promise<string | undefined> {
  storeId ??= Promise.resolve()
    .then(() => bridgeChrome().cookies.getAllCookieStores())
    .then((stores: { id?: string }[] | undefined) => stores?.[0]?.id)
    .catch(() => undefined);
  return storeId;
}

const withStoreId = (value: any, id: string | undefined) => (value && id !== undefined ? { ...value, storeId: id } : value);

export const cookiesOnChanged = resolvingEvent<CookieChangeInfo>('cookies', 'onChanged', async (info) => {
  if (!info.cookie) return null;
  return [{ ...info, cookie: withStoreId(info.cookie, await cookieStoreId()) }];
});

/** Once the context listens to onChanged, a change it makes waits for Lilo to know it listens, so it hears the change. */
function cookieCall(method: string) {
  return (details: any, callback?: (result?: unknown) => void) => callbackify(async () => {
    await gapListenerReported('cookies.onChanged');
    const id = await cookieStoreId();
    if (details?.storeId !== undefined && details.storeId !== id) throw new Error(`Invalid cookie store id: "${details.storeId}".`);
    const result = await gapCall('cookies', method, { details: details ?? {} });
    return Array.isArray(result) ? result.map((cookie) => withStoreId(cookie, id)) : withStoreId(result, id);
  }, callback);
}

export const cookiesReplace = {
  get: cookieCall('get'),
  getAll: cookieCall('getAll'),
  set: cookieCall('set'),
  remove: cookieCall('remove'),
};

/**
 * cookies.getPartitionKey for a tab's main frame, as Chrome checks it. Lilo knows neither WebKit's
 * frame ids nor document ids, so another frame or a document fails.
 */
export function getPartitionKey(details: { tabId?: number; frameId?: number; documentId?: string }, callback?: (details: unknown) => void) {
  return callbackify(async () => {
    const { tabId, frameId, documentId } = details ?? {};
    if (documentId !== undefined) throw new Error('Invalid `documentId`.');
    if (tabId === undefined) {
      if (frameId === undefined) throw new Error('Either `documentId` or `tabId` must be specified.');
      throw new Error(frameId === 0 ? '`frameId` may not be 0 if no `tabId` is present.' : 'Invalid `frameId`.');
    }
    const [tab] = await tabPositions([tabId]);
    if (!tab || tab.windowPosition < 0) throw new Error('Invalid `tabId`.');
    if ((frameId ?? 0) !== 0) throw new Error('Invalid `frameId`.');
    return gapCall('cookies', 'getPartitionKey', { tab });
  }, callback);
}
