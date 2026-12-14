import WebKit

/// Suspends and resumes a live background engine so a returning tab resumes instantly. `_suspendPage:` does the real work (bfcache);
/// the media pause covers pages WebKit declines to suspend.
@MainActor
final class CompositeFreezer {
    /// Pages WebKit holds suspended: most WKWebView calls on them raise NSInternalInconsistencyException,
    /// so code that only holds a raw web view (bridges replying to a page) checks here and skips.
    static let suspendedWebViews = NSHashTable<WKWebView>.weakObjects()

    /// For `PageWorld.bridgeWorld`, top document: fails while the page holds a Web Lock. `navigator.locks.query()` lists the
    /// whole origin's locks, so a short lock of its own tells which client is the page.
    static let webLockCheck = #"""
    const locks = navigator.locks;
    if (!locks) return;
    const name = crypto.randomUUID();
    let held = false;
    try {
      await locks.request(name, { ifAvailable: true }, async () => {
        const all = (await locks.query()).held, page = all.find(lock => lock.name === name).clientId;
        held = all.some(lock => lock.clientId === page && lock.name !== name);
      });
    } catch (e) {}
    if (held) throw 0;
    """#

    /// WebKit's `scripting.executeScript` calls `_callAsyncJavaScript:` after an async frame-tree round trip, which a slow
    /// background process can stretch past any extension loan: on a page frozen meanwhile the call fails instead of raising.
    private static let failsAsyncJavaScriptWhileSuspended: Void = {
        let selector = NSSelectorFromString("_callAsyncJavaScript:arguments:inFrame:inContentWorld:withUserGesture:completionHandler:")
        guard let method = unsafe class_getInstanceMethod(WKWebView.self, selector) else { return }
        typealias Completion = @convention(block) (Any?, Error?) -> Void
        typealias CallMethod = @convention(c) (WKWebView, Selector, NSString, NSDictionary?, WKFrameInfo?, WKContentWorld, Bool, Completion?) -> Void
        let original = unsafe unsafeBitCast(method_getImplementation(method), to: CallMethod.self)
        typealias CallBlock = @convention(block) (WKWebView, NSString, NSDictionary?, WKFrameInfo?, WKContentWorld, Bool, Completion?) -> Void
        let call: CallBlock = { webView, body, arguments, frame, world, userGesture, completion in
            guard MainActor.assumeIsolated({ suspendedWebViews.contains(webView) }) else {
                return original(webView, selector, body, arguments, frame, world, userGesture, completion)
            }
            completion?(nil, WKError(.javaScriptExceptionOccurred))
        }
        unsafe method_setImplementation(method, imp_implementationWithBlock(call))
    }()

    func freeze(_ webView: WKWebView) {
        _ = Self.failsAsyncJavaScriptWhileSuspended
        // A frozen tab is silent, whether or not WebKit suspends its page.
        webView.pauseAllMediaPlayback()
        // WebKit flips its suspended flag synchronously, before the async reply.
        WebViewPrivateAccessors(webView).invoke("_suspendPage:") { _ in }
        Self.suspendedWebViews.add(webView)
    }

    func resume(_ webView: WKWebView, completion: @escaping () -> Void = {}) {
        if !WebViewPrivateAccessors(webView).invoke("_resumePage:", completion: { _ in completion() }) { completion() }
        Self.suspendedWebViews.remove(webView)
    }
}
