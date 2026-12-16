import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import { cookiesOnChanged, cookiesReplace } from './cookies.ts';

describe('cookies.onChanged', () => {
  it('delivers changes in order with the store id WebKit reports', async () => {
    (globalThis as any).chrome = { cookies: { getAllCookieStores: async () => [{ id: 'store-1', tabIds: [] }] } };
    const heard: any[] = [];
    const two = new Promise<void>((resolve) => {
      cookiesOnChanged.addListener((info) => {
        heard.push(info);
        if (heard.length === 2) resolve();
      });
    });

    cookiesOnChanged.dispatch({ cookie: { name: 'a', value: '1' }, removed: true, cause: 'overwrite' });
    cookiesOnChanged.dispatch({ cookie: { name: 'a', value: '2' }, removed: false, cause: 'explicit' });
    await two;

    assert.deepEqual(heard.map((info) => [info.cookie.value, info.cookie.storeId, info.cause, info.removed]), [
      ['1', 'store-1', 'overwrite', true],
      ['2', 'store-1', 'explicit', false],
    ]);
  });
});

describe('cookies calls', () => {
  it('throws Chrome schema errors before calling Lilo', () => {
    const signature = (method: string, details: string) =>
      `Error in invocation of cookies.${method}(${details} details, optional function callback): Error at parameter 'details': `;
    assert.throws(() => cookiesReplace.get({ url: 'https://a.example/' } as any), {
      name: 'TypeError',
      message: `${signature('get', 'cookies.CookieDetails')}Missing required property 'name'.`,
    });
    assert.throws(() => cookiesReplace.remove({ name: 'a' } as any), {
      message: `${signature('remove', 'cookies.CookieDetails')}Missing required property 'url'.`,
    });
    assert.throws(() => cookiesReplace.set({ url: 'https://a.example/', expirationDate: true } as any), {
      message: `${signature('set', 'object')}Error at property 'expirationDate': Invalid type: expected number, found boolean.`,
    });
    assert.throws(() => cookiesReplace.getAll({ secure: 1 } as any), {
      message: `${signature('getAll', 'object')}Error at property 'secure': Invalid type: expected boolean, found integer.`,
    });
    assert.throws(() => cookiesReplace.get({ url: 'https://a.example/', name: 'a', value: 'b' } as any), {
      message: `${signature('get', 'cookies.CookieDetails')}Unexpected property: 'value'.`,
    });
    assert.throws(() => cookiesReplace.set({ url: 'https://a.example/', sameSite: 'none' } as any), {
      message: `${signature('set', 'object')}Error at property 'sameSite': Value must be one of lax, no_restriction, strict, unspecified.`,
    });
    for (const call of [() => (cookiesReplace.getAll as any)(), () => cookiesReplace.getAll([] as any), () => cookiesReplace.getAll({}, 'x' as any)]) {
      assert.throws(call, { message: 'Error in invocation of cookies.getAll(object details, optional function callback): No matching signature.' });
    }
    assert.throws(() => cookiesReplace.get({ url: 'https://a.example/', name: 'a', value: 'b' } as any, null as any), {
      message: `${signature('get', 'cookies.CookieDetails')}Unexpected property: 'value'.`,
    }, 'a null callback is one left out');
    assert.throws(() => cookiesReplace.get({ name: undefined, value: 'b', url: 'https://a.example/' } as any), {
      message: `${signature('get', 'cookies.CookieDetails')}Missing required property 'name'.`,
    });
    assert.throws(() => cookiesReplace.get(Object.create({ url: 'https://a.example/', name: 'a' })), {
      message: `${signature('get', 'cookies.CookieDetails')}Missing required property 'name'.`,
    });
    assert.throws(() => cookiesReplace.getAll({ secure: 2 ** 31 } as any), {
      message: `${signature('getAll', 'object')}Error at property 'secure': Invalid type: expected boolean, found number.`,
    });
    assert.throws(() => cookiesReplace.getAll({ partitionKey: [] } as any), {
      message: `${signature('getAll', 'object')}Error at property 'partitionKey': Invalid type: expected object, found array.`,
    });
    assert.throws(() => cookiesReplace.getAll({ toString: 'x' } as any), {
      message: `${signature('getAll', 'object')}Unexpected property: 'toString'.`,
    });
  });
});
