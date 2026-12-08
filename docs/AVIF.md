<p align="center"><a href="../README.md">&larr; Back to the README</a></p>

# AVIF: Chromium's own decoder

> **Status: built, run on the TCL C06, and measured.**
>
> | Part | State |
> |---|---|
> | Viewer (`WebPhoto.kt`) | The AVIF-Gallery approach, in the app: a black page, one `<img>` with `object-fit: contain`, and the file served straight from disk by `shouldInterceptRequest`. Nothing is decoded, scaled or re-encoded by us. On the TV: **4000×6000 in 987 / 1083 / 1084 ms** cold (three fresh launches), **175 ms** on a reopen, 1280×720 in **540 ms** cold and **38–97 ms** warm. |
> | Grid and list previews (`HiddenWebAvif.kt`, below) | Unchanged: the AV1 decoder under 1920×1088, the headless canvas → WebP page above it. 0.8–4.8 s cold, 1–4 ms from cache. |
> | The TCL C06's WebView | `com.google.android.webview 158.0.8127.92` — well past the Chromium 85 AVIF minimum. |
> | Cost on the TV | **90.3 MB** PSS with the 24 MP picture on screen (the old canvas rescue peaked at 104.7 MB); **85.8 MB** 30 s after closing the viewer, when `image web release` logs. Idle, with no WebView ever created, is 51.9 MB. |
>
> Two WebView-specific bugs had to be fixed to get here:
> - A `loadDataWithBaseURL` load with an `https` base URL navigated to that URL instead of using the data, so the tab sat on `chrome-error://chromewebdata/` with no scripts. The page is now served by `shouldInterceptRequest` and loaded with `loadUrl`.
> - `height: 100%` and then `100vh` on the `<img>` both collapsed to a **0 px** box in this WebView: the photo decoded (4000×6000 reported, correctly times) and then painted nothing. The page now sizes the image in pixels from its container (`fit()`), the only form that survived.

## Why

This is the AVIF-Gallery design, which was measured to be the fastest route on
this TV: hand the file to an `<img>` and let Chromium's decoder paint it. There
is no `avif-parse`, no MediaCodec still, no YUV → bitmap conversion, no canvas,
no WebP re-encode and no bitmap to allocate ourselves — and no 1920×1088 cap,
because Chromium's software decoder has none.

The previous AVIF viewer path did all of those: Rust pulled the AV1 bitstream
out of the container, `c2.android.av1.decoder` decoded it, and the hidden page
scaled it into a canvas and handed back WebP, which Kotlin turned into a
`Bitmap`. The 4000×6000 sample took **7798 ms** that way (page 0.9 s, AV1
decode 2026 ms, canvas + WebP 3717 ms), and 24 MP of bitmap, WebP and base64 sat
in memory on top of it. The same file now takes **1084 ms**, most of which is
Chromium reading and decoding it once.

The catch is that the picture is drawn by the WebView, so the viewer is a
WebView page rather than a Compose `Image` for AVIF. Zoom, pan and the rest of
the viewer's chrome are unchanged: the page scales its own `<img>`, and the
Compose overlay (title, timings, action bar) draws above it.

## Which path is used where

| Where | Who decodes | Why |
|---|---|---|
| Full-screen viewer, AVIF | **`WebPhoto`**: the WebView page's `<img>` | Fastest measured path (1.1 s for 24 MP) and no size ceiling. Nothing crosses the JavaScript bridge. |
| Grid and list previews, AVIF | `AvifStill` (AV1 decoder) under 1920×1088, else `HiddenWebAvif` | A preview needs a real `Bitmap` to encode into the cache's JPEG; the headless page produces one. |
| Everything else | `decodeAny` in `ImageViewer` | Untouched: platform JPEG above 8 MP, Rust below, HEIC through the platform, RAW from its embedded preview. |

AVIF no longer reaches `decodeAny` at all: `ImageViewer` checks
`MediaFormats.decodeRoute(path)` and mounts the page instead. That check is the
same one-line switch the table above describes, so moving a format between the
two paths is still a one-line change.

## The viewer page

The whole page is the gallery: black, one `<img>`, `object-fit: contain`.

```html
<style>
  html, body { margin: 0; background: #000; overflow: hidden; }
  #viewer { position: fixed; top: 0; right: 0; bottom: 0; left: 0; overflow: hidden; }
  #img { position: absolute; top: 0; left: 0; object-fit: contain;
         display: block; transform-origin: center center; }
</style>
<div id="viewer"><img id="img" alt=""></div>
```

- **Sized in pixels, not percentages.** `fit()` sets the image's width and
  height from `#viewer.clientWidth/clientHeight` on load, on resize and before
  every show. Percentages and `vh` both produced a zero-height box here.
- **The bytes never touch JavaScript.** `showImage('/file/<id>')` is the whole
  protocol; `shouldInterceptRequest` answers that path with a `FileInputStream`
  as `image/avif`. No base64, no blob, no bridge payload.
- **One WebView, released when idle.** Created on first use, destroyed 20 s
  after the viewer is left (`image web release`), and immediately if its
  renderer dies. Creating the page also releases the preview WebView, so only
  one Chromium renderer is alive at a time on a 1 GB TV.
- **The page reports what happened.** A 20 s timer turns a page that never
  answers into a message instead of a spinner, and `img.onerror` becomes
  "Chromium could not decode this picture."
- **D-pad stays in Compose.** The WebView is not focusable and does not take
  descendant focus, so arrows/OK/BACK keep working; `setTransform()` applies the
  viewer's zoom and pan to the `<img>`.

## How the headless thumbnail path works

```
ImageViewer (IO thread)
  └─ HiddenWebAvif.decode(path, maxDim)         blocks, one decode at a time
       ├─ main thread: create WebView (lazy), load decoder page
       │     never attached to a window, so nothing is drawn
       ├─ page runs  decodeAvif(id, maxDim, 0.92)
       │     <img src="https://avif.vaultline.invalid/file/<id>">
       │        └─ shouldInterceptRequest streams the file from disk
       │     img.decode() -> canvas scaled to maxDim -> WebP (alpha kept)
       │     VaultlineAvif.done(id, srcW, srcH, base64)
       └─ Base64 -> BitmapFactory -> Bitmap  (same type the viewer already shows)
```

Rules the implementation keeps (do not relax them without a reason):

- **No network, no new permission.** Do not add `INTERNET`. The `.invalid` host
  can never resolve, and every request other than the one file is answered with
  an empty 404 by `shouldInterceptRequest`.
- **JavaScript never chooses a path.** It only sees a random per-request id; Kotlin
  maps the id to the file. The bridge ignores any id that is not the current one.
- **The file is data, not a page.** It is served as `image/avif` and only ever
  used as an `<img>`. The page's CSP is `default-src 'none'; img-src <origin>;
  script-src 'unsafe-inline'`, and file, content and DOM-storage access are off.
- **One WebView, created on first use, destroyed when idle.** It is released
  after 30 s without use, on low-memory trims, and whenever a decode times out,
  so a wedged page is thrown away rather than reused.
- **A dead renderer must not kill the app.** `onRenderProcessGone` is handled and
  returns `true`; the pending decode fails with a message instead of crashing.
- **No WebView on the TV is an answer, not a crash.** Construction failure is
  caught, remembered for the session, and reported as "no usable WebView".
- **Orientation, scaling and colour are done by Chromium** (it applies the AVIF
  rotation/mirror boxes and colour conversion itself). Confirm with a rotated
  AVIF and a 10-bit AVIF on the TV; both are on the checklist below.

## The files

Two Kotlin files, no Rust change, no Gradle dependency (`android.webkit` is in
the platform).

- `core/WebPhoto.kt` (viewer): the single WebView, the page above, the request
  hook, `show`/`setTransform`/`detach`, and a `Listener` that reports
  `onLoaded(width, height, ms)` or `onFailed(message)` to the viewer.
- `core/HiddenWebAvif.kt` (previews, full file below): unchanged from the
  earlier change, still the headless canvas → WebP page.
- `ui/ImageViewer.kt`: AVIF rows skip `decodeAny` and mount an `AndroidView`
  with `WebPhoto.view()`; zoom/pan go to `WebPhoto.setTransform()`; DETAILS
  shows the size the page reports.
- `MainActivity.kt`: `WebPhoto.init()` happens in `WebPhoto.view()`'s context;
  `HiddenWebAvif.init(applicationContext)` and the `onTrimMemory` override stay
  for the preview path.
- `proguard-rules.pro`: both JavaScript bridges are kept by name.

### `HiddenWebAvif.kt`

```kotlin
package dev.vaultline.tv.core

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Base64
import android.util.Log
import android.webkit.ConsoleMessage
import android.webkit.JavascriptInterface
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebChromeClient
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import java.io.ByteArrayInputStream
import java.io.File
import java.io.FileInputStream
import java.io.IOException
import java.util.UUID
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/**
 * AVIF stills through a hidden WebView.
 *
 * Last resort after [AvifStill] (MediaCodec) and the platform decoder. A single
 * WebView that is never attached to a window loads a tiny local page; the page
 * loads the AVIF as an <img>, lets Chromium decode and scale it, and hands the
 * result back as WebP (alpha is kept). Nothing is ever drawn and nothing leaves
 * the device: every request except the one file is answered with an empty 404.
 *
 * Blocking. Call it from a background thread, as ImageViewer already does.
 */
object HiddenWebAvif {
    private const val HOST = "avif.vaultline.invalid" // .invalid never resolves
    private const val ORIGIN = "https://$HOST"
    private const val PAGE_TIMEOUT_MS = 8_000L
    private const val DECODE_TIMEOUT_MS = 12_000L
    private const val IDLE_RELEASE_MS = 30_000L
    private const val WEBP_QUALITY = "0.92"

    private val pageHtml = """
        <!doctype html>
        <meta charset="utf-8">
        <meta http-equiv="Content-Security-Policy"
              content="default-src 'none'; img-src $ORIGIN; script-src 'unsafe-inline'">
        <script>
        async function decodeAvif(id, maxDim, quality) {
          const t0 = Date.now();
          console.log('decodeAvif start ' + id + ' maxDim=' + maxDim);
          try {
            const img = new Image();
            img.src = '/file/' + id;
            await img.decode();
            console.log('decodeAvif decoded ' + img.naturalWidth + 'x' + img.naturalHeight +
              ' in ' + (Date.now() - t0) + ' ms');
            const sw = img.naturalWidth, sh = img.naturalHeight;
            if (!sw || !sh) throw new Error('empty image');
            const k = Math.min(1, maxDim / Math.max(sw, sh));
            const w = Math.max(1, Math.round(sw * k));
            const h = Math.max(1, Math.round(sh * k));
            const canvas = document.createElement('canvas');
            canvas.width = w;
            canvas.height = h;
            const ctx = canvas.getContext('2d');
            ctx.imageSmoothingQuality = 'high';
            ctx.drawImage(img, 0, 0, w, h);
            img.removeAttribute('src');
            const blob = await new Promise(r => canvas.toBlob(r, 'image/webp', quality));
            if (!blob) throw new Error('the page could not re-encode the picture');
            const url = await new Promise((ok, no) => {
              const fr = new FileReader();
              fr.onload = () => ok(fr.result);
              fr.onerror = () => no(fr.error);
              fr.readAsDataURL(blob);
            });
            console.log('decodeAvif webp ready in ' + (Date.now() - t0) + ' ms');
            VaultlineAvif.done(id, sw, sh, url.substring(url.indexOf(',') + 1));
          } catch (e) {
            const v = (navigator.userAgent.match(/Chrome\/(\d+)/) || [])[1] || '?';
            VaultlineAvif.fail(id, 'WebView (Chromium ' + v + ') could not decode this AVIF: ' +
              (e && e.message || e));
          }
        }
        </script>
    """.trimIndent()

    private val main = Handler(Looper.getMainLooper())
    private val lock = Any()
    private val idleRelease = Runnable { destroyOnMain() }

    @Volatile private var appContext: Context? = null
    @Volatile private var current: Pending? = null
    @Volatile private var unavailableReason: String? = null
    private var webView: WebView? = null            // main thread only
    private var pageReady: CountDownLatch? = null   // main thread only

    /** Why the last [decode] returned null. */
    @Volatile
    var lastError: String? = null
        private set

    fun init(context: Context) {
        appContext = context.applicationContext
    }

    /**
     * Decodes [path] and returns a bitmap no larger than [maxDim] on its long
     * edge, or null with the reason in [lastError]. One decode at a time: on a
     * 1 GB TV two full-size AVIF decodes at once is how the renderer gets killed.
     */
    fun decode(path: String, maxDim: Int): Bitmap? =
        synchronized(lock) { decodeLocked(path, maxDim) }

    /** Drops the WebView and its Chromium renderer. Safe from any thread. */
    fun release() {
        main.post { destroyOnMain() }
    }

    private fun decodeLocked(path: String, maxDim: Int): Bitmap? {
        check(Looper.myLooper() != Looper.getMainLooper()) {
            "HiddenWebAvif.decode blocks; call it off the main thread."
        }
        lastError = null
        val context = appContext ?: return failed("HiddenWebAvif.init() was not called.")
        unavailableReason?.let { return failed(it) }

        val file = File(path)
        if (!file.isFile || !file.canRead()) return failed("The AVIF file cannot be read.")

        val started = SystemClock.elapsedRealtime()
        val pending = Pending(UUID.randomUUID().toString().replace("-", ""), file)

        val ready = onMain { ensurePage(context) }
            ?: return failed(unavailableReason ?: "The hidden WebView did not start.")
        if (!ready.await(PAGE_TIMEOUT_MS, TimeUnit.MILLISECONDS)) {
            release()
            return failed("The hidden WebView page did not load within ${PAGE_TIMEOUT_MS / 1000} s.")
        }

        current = pending
        try {
            onMain {
                webView?.evaluateJavascript("decodeAvif('${pending.id}', $maxDim, $WEBP_QUALITY)", null)
            }
            if (!pending.finished.await(DECODE_TIMEOUT_MS, TimeUnit.MILLISECONDS)) {
                release() // a stuck page is thrown away; the next call builds a clean one
                return failed("The hidden WebView did not answer within ${DECODE_TIMEOUT_MS / 1000} s.")
            }
        } finally {
            current = null
        }
        scheduleIdleRelease()

        val bytes = pending.bytes
            ?: return failed(pending.error ?: "The hidden WebView returned no picture.")
        val bitmap = BitmapFactory.decodeByteArray(bytes, 0, bytes.size)
            ?: return failed("The picture from the hidden WebView could not be read.")
        Log.i(
            "Vaultline",
            "avif web path=$path src=${pending.sourceWidth}x${pending.sourceHeight} " +
                "out=${bitmap.width}x${bitmap.height} ms=${SystemClock.elapsedRealtime() - started}",
        )
        return bitmap
    }

    private fun failed(message: String): Bitmap? {
        lastError = message
        Log.w("Vaultline", "avif web failed: $message")
        return null
    }

    /** Runs [block] on the main thread and waits for it. Never throws. */
    private fun <T> onMain(block: () -> T): T? {
        var value: T? = null
        val done = CountDownLatch(1)
        main.post {
            try {
                value = block()
            } catch (t: Throwable) {
                Log.w("Vaultline", "avif web main-thread step failed: $t")
            } finally {
                done.countDown()
            }
        }
        return if (done.await(PAGE_TIMEOUT_MS, TimeUnit.MILLISECONDS)) value else null
    }

    @SuppressLint("SetJavaScriptEnabled") // our own page only; every other request is refused
    private fun ensurePage(context: Context): CountDownLatch? {
        main.removeCallbacks(idleRelease)
        if (webView != null) return pageReady
        return try {
            val ready = CountDownLatch(1)
            val created = WebView(context)
            created.settings.apply {
                javaScriptEnabled = true
                allowFileAccess = false
                allowContentAccess = false
                domStorageEnabled = false
                cacheMode = WebSettings.LOAD_NO_CACHE
                safeBrowsingEnabled = false
                setSupportZoom(false)
            }
            // Detached WebViews can have their renderer demoted; keep it at normal priority.
            created.setRendererPriorityPolicy(WebView.RENDERER_PRIORITY_IMPORTANT, false)
            created.addJavascriptInterface(Bridge, "VaultlineAvif")
            // The page's own console is the only place a JavaScript failure shows
            // up; without this a bridge that never fires is indistinguishable
            // from a decode that is merely slow.
            created.webChromeClient = object : WebChromeClient() {
                override fun onConsoleMessage(message: ConsoleMessage): Boolean {
                    Log.i(
                        "Vaultline",
                        "avif web console ${message.messageLevel()}: ${message.message()} " +
                            "@${message.lineNumber()}",
                    )
                    return true
                }
            }
            created.webViewClient = object : WebViewClient() {
                override fun onPageFinished(view: WebView, url: String?) {
                    ready.countDown()
                }

                override fun shouldInterceptRequest(
                    view: WebView,
                    request: WebResourceRequest,
                ): WebResourceResponse = serve(request)

                override fun onRenderProcessGone(
                    view: WebView,
                    detail: RenderProcessGoneDetail,
                ): Boolean {
                    current?.fail("The WebView's renderer was stopped (low memory?).")
                    destroyOnMain()
                    return true // handled: without this the whole app is killed
                }
            }
            webView = created
            pageReady = ready
            Log.i("Vaultline", "avif web provider=${WebView.getCurrentWebViewPackage()?.let { "${it.packageName} ${it.versionName}" }}")
            // The page is served by [serve], not passed inline: a data load with an
            // https base URL makes this WebView navigate to that URL instead, and
            // the tab ends up on Chromium's network error page
            // (document.URL = chrome-error://chromewebdata/, no scripts).
            created.loadUrl("$ORIGIN/")
            ready
        } catch (t: Throwable) {
            unavailableReason = "This TV has no usable WebView (${t.javaClass.simpleName})."
            null
        }
    }

    /** The decoder page and the current id's file, only as GET, only on our own host. Else 404. */
    private fun serve(request: WebResourceRequest): WebResourceResponse {
        val url = request.url
        if (request.method != "GET" || url.scheme != "https" || url.host != HOST) {
            return refuse()
        }
        if (url.path == "/") {
            return WebResourceResponse(
                "text/html",
                "utf-8",
                200,
                "OK",
                mapOf("Cache-Control" to "no-store"),
                ByteArrayInputStream(pageHtml.toByteArray(Charsets.UTF_8)),
            )
        }
        val pending = current ?: return refuse()
        if (url.path != "/file/${pending.id}") return refuse()
        return try {
            WebResourceResponse(
                "image/avif",
                null,
                200,
                "OK",
                mapOf("Cache-Control" to "no-store"),
                FileInputStream(pending.file),
            )
        } catch (e: IOException) {
            refuse()
        }
    }

    private fun refuse() = WebResourceResponse(
        "text/plain",
        "utf-8",
        404,
        "Not Found",
        emptyMap(),
        ByteArrayInputStream(ByteArray(0)),
    )

    private fun scheduleIdleRelease() {
        main.removeCallbacks(idleRelease)
        main.postDelayed(idleRelease, IDLE_RELEASE_MS)
    }

    private fun destroyOnMain() {
        main.removeCallbacks(idleRelease)
        val old = webView ?: return
        webView = null
        pageReady = null
        Log.i("Vaultline", "avif web release")
        runCatching {
            old.stopLoading()
            old.removeJavascriptInterface("VaultlineAvif")
            old.destroy()
        }
    }

    private class Pending(val id: String, val file: File) {
        val finished = CountDownLatch(1)
        @Volatile var bytes: ByteArray? = null
        @Volatile var error: String? = null
        @Volatile var sourceWidth = 0
        @Volatile var sourceHeight = 0

        fun fail(message: String) {
            error = message
            finished.countDown()
        }
    }

    /** Called by the page. Runs on a WebView thread, so it must not take [lock]. */
    object Bridge {
        @JavascriptInterface
        fun done(id: String, sourceWidth: Int, sourceHeight: Int, base64: String) {
            val pending = current?.takeIf { it.id == id } ?: return
            pending.sourceWidth = sourceWidth
            pending.sourceHeight = sourceHeight
            val decoded = runCatching { Base64.decode(base64, Base64.DEFAULT) }.getOrNull()
            if (decoded == null) {
                pending.fail("The hidden WebView returned an unreadable picture.")
            } else {
                pending.bytes = decoded
                pending.finished.countDown()
            }
        }

        @JavascriptInterface
        fun fail(id: String, message: String) {
            current?.takeIf { it.id == id }?.fail(message)
        }
    }
}
```

## Verify on the TV

Do these in order; each one answers a question the code cannot.

```bash
# 1. Does this TV have a WebView, and is it new enough? AVIF needs Chromium 85+.
adb shell dumpsys webviewupdate | grep -E "Current WebView package|versionName"

# 2. Open an AVIF that currently fails (or temporarily stub AvifStill.decode to
#    return null) and read the result. A good run prints one 'avif web' line.
adb logcat -c
adb shell am start -n dev.vaultline.tv/.MainActivity --es path /storage/<volume>/<folder-with-avif>
adb logcat -d | grep -E "avif web|image token|image failed"

# 3. What did it cost? Compare before and after the first WebView decode, then
#    again 40 s later (the idle release should give most of it back).
adb shell dumpsys meminfo dev.vaultline.tv | grep -E "TOTAL PSS|Native Heap|Java Heap"
adb shell ps -A | grep -i -E "webview|sandboxed"
```

Checklist (results are also in `STATUS.md`):

- [x] `versionName` from step 1 is 85 or higher. Measured: 158.0.8127.92.
- [x] The 4000×6000 AVIF **draws on the panel**, not just decodes: `screencap`
      of the TV shows the photo full-screen in the viewer with `1084 ms  1 / 1`,
      the Compose title and action bar drawn above it. **987 / 1083 / 1084 ms**
      across three fresh launches; **175 ms** when the page is already alive.
      The old canvas rescue took 7798 ms for the same file.
- [x] 1280×720 AVIF: **540 ms** with a cold page, **38–97 ms** warm (the page
      cached and the file small). 10-bit 1280×720 renders correctly, colours
      included; noise 1200×900 renders in 69 ms warm.
- [x] PSS: **90.3 MB** with the 24 MP picture on screen, against 51.9 MB idle
      with no WebView ever created, and **85.8 MB** 30 s after closing the
      viewer when `image web release` logs. The old canvas rescue peaked at
      104.7 MB. The Chromium renderer process still lingers after `destroy()`,
      as it did before.
- [x] D-pad works with the WebView on screen: NEXT stepped 4/6 → 5/6 → 6/6
      (clamped at the end), BACK closed the viewer and the WebView released
      30 s later, OK zoomed to 2× and the CSS transform clipped inside the
      viewer's box.
- [x] The other formats are untouched: a 1280 px JPEG still decodes through
      `decodeAny` in 870 ms, and a folder of 6 AVIFs opened with no crash.
- [ ] A truncated AVIF shows a typed message. **It does not**, on this WebView:
      Chromium decodes whatever the file contains and shows a partial picture.
      `head_only.avif` (2 KB of a 4000×6000 file) and `big_trunc.avif` both
      report 4000×6000 and paint, with no error and no hang. The 20 s page
      timeout was not exercised by any file tried here.
- [ ] A rotated/mirrored AVIF (`irot`/`imir`) shows upright. **Not tested.**
- [ ] An AVIF with transparency shows through to the black page background.
      **Not tested** through this path (the page is black, so it should — but
      that is reasoning, not a measurement).
- [x] Nothing in `adb logcat` shows a network request, and the manifest has no
      `INTERNET` permission.

If the first decode stalls until the 8 s page timeout on this WebView, a
detached WebView is being throttled there. The fallback is to attach the same
WebView as a 1×1 px child with `alpha = 0.01f` to the activity's content view
(still invisible, but treated as on-screen). Try that only if the log shows the
page never finishing; do not do it pre-emptively. **Not needed on the TCL
C06:** the detached view loaded, decoded and answered; the one stall seen there
was the `chrome-error://chromewebdata/` load bug described above.

## Limits, stated plainly

- **The viewer shows a WebView's picture, not a `Bitmap`.** Zoom is a CSS
  transform on the `<img>` (no re-decode), and the Compose overlay draws above
  it, but anything that needs pixels in Kotlin (a future crop, histogram or
  share sheet) has to ask the page, not the viewer. The old ladder
  (`AvifStill` → `HiddenWebAvif`) is still in the tree for previews.
- **Cold start is WebView start.** 987–1084 ms for the 24 MP file includes
  creating the WebView and loading the page; the page is destroyed 20 s after
  the viewer closes, so a later session pays it again. Reopening the same
  picture while the page is alive costs 175 ms.
- **The page decodes at the panel's size, not at a size we choose.** Chromium
  decides the decode scale; there is no `maxDim` knob for AVIF any more (the
  setting still governs JPEG/PNG/RAW).
- Animated AVIF shows its first frame, as the MediaCodec path did.
- **Previews above 1920×1088 still cost a WebView** (1–4.8 s cold, 1–4 ms
  cached): one shared headless WebView, one decode at a time, and only for
  files with nothing in the preview cache.
