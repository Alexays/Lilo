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

// Chrome's schema of each call's details: their type in its signature, their properties' types, the required ones.
const SAME_SITE = ['lax', 'no_restriction', 'strict', 'unspecified'];
const KEY_TYPES = { url: 'string', name: 'string', storeId: 'string', partitionKey: 'object' };
const SCHEMAS: Record<string, { type: string; properties: Record<string, string>; required: string[] }> = {
  get: { type: 'cookies.CookieDetails', properties: KEY_TYPES, required: ['name', 'url'] },
  getAll: {
    type: 'object',
    properties: { ...KEY_TYPES, url: 'string', domain: 'string', path: 'string', secure: 'boolean', session: 'boolean' },
    required: [],
  },
  set: {
    type: 'object',
    properties: { ...KEY_TYPES, value: 'string', domain: 'string', path: 'string', secure: 'boolean', httpOnly: 'boolean',
      sameSite: 'string', expirationDate: 'number' },
    required: ['url'],
  },
  remove: { type: 'cookies.CookieDetails', properties: KEY_TYPES, required: ['name', 'url'] },
};

// V8's names, as Chrome's errors give them: a number is an integer when it is an int32.
const typeName = (value: unknown) => {
  if (value === null) return 'null';
  if (Array.isArray(value)) return 'array';
  return typeof value === 'number' && (value | 0) === value && !Object.is(value, -0) ? 'integer' : typeof value;
};

/** Throws the TypeError Chrome's binding throws for arguments its schema refuses, checked in Chrome's order: the
 * details' own keys, then the required properties missing. */
function checkDetails(method: string, details: any, callback: unknown) {
  const { type, properties, required } = SCHEMAS[method];
  const invocation = `Error in invocation of cookies.${method}(${type} details, optional function callback): `;
  if (typeName(details) !== 'object' || (callback != null && typeof callback !== 'function')) {
    throw new TypeError(`${invocation}No matching signature.`);
  }
  const fail = (error: string): never => {
    throw new TypeError(`${invocation}Error at parameter 'details': ${error}`);
  };
  const missing = (name: string) => fail(`Missing required property '${name}'.`);
  for (const name of Object.keys(details)) {
    const value = details[name];
    if (!Object.hasOwn(properties, name)) fail(`Unexpected property: '${name}'.`);
    if (value === undefined || value === null) {
      if (required.includes(name)) missing(name);
      continue;
    }
    const expected = properties[name], found = typeName(value);
    if (found !== expected && !(expected === 'number' && found === 'integer')) {
      fail(`Error at property '${name}': Invalid type: expected ${expected}, found ${found}.`);
    }
    if (name === 'sameSite' && !SAME_SITE.includes(value)) fail(`Error at property 'sameSite': Value must be one of ${SAME_SITE.join(', ')}.`);
  }
  for (const name of required) if (!Object.hasOwn(details, name)) missing(name);
}

/** Once the context listens to onChanged, a change it makes waits for Lilo to know it listens, so it hears the change. */
function cookieCall(method: string) {
  return (details: any, callback?: (result?: unknown) => void) => {
    checkDetails(method, details, callback);
    return callbackify(async () => {
      await gapListenerReported('cookies.onChanged');
      const id = await cookieStoreId();
      if (details?.storeId !== undefined && details.storeId !== id) throw new Error(`Invalid cookie store id: "${details.storeId}".`);
      const result = await gapCall('cookies', method, { details: details ?? {} });
      return Array.isArray(result) ? result.map((cookie) => withStoreId(cookie, id)) : withStoreId(result, id);
    }, callback);
  };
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
