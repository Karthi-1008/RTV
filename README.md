# Vaultline

A fast, D-pad-first file manager for Android TV, with a Rust core and a thin
Kotlin shell. Built and verified against a TCL C06 (MStar MT5867, Android 11,
720p, 1 GB RAM, 32-bit userspace).

## What works today

- Browses internal storage and OS-mounted USB volumes at real paths.
- Grid and dense list modes, natural sorting, sort by name/size/date/type.
- Custom TV focus ring and an on-screen **D-pad action bar** (UP, SORT, ORDER,
  LAYOUT, RESCAN, SETTINGS). The remote's MENU key is optional: every action is
  reachable with arrows and OK, because many TV remotes never send KEYCODE_MENU.
- **Thumbnails** in both grid and list, for every format this TV can decode:
  JPEG, PNG, GIF, WebP, BMP, TIFF, HEIC/HEIF, camera RAW, AVIF, and
  MP4/M4V/MOV/MKV/WebM/TS/FLV/WMV/MPG/MXF up to 1080p. AV1 video and frames
  wider than 1920 px keep their class glyph instead, because each of those costs
  a second or more per cell on this SoC. `MediaFormats` is the single table that
  decides, for the grid, the list and the viewer alike (including the 8 MP
  switch to the platform JPEG decoder). Pixels come from Rust (the TV's hardware
  decoder for video, its AV1 decoder or the hidden WebView for AVIF) and are
  cached in memory and on disk; measured cold: JPEG 110 ms, PNG 120 ms, WebP
  116 ms, GIF 208 ms, RAW (CR2 442 ms, NEF 145 ms), H.264 frame 299–402 ms, HEVC
  346 ms, MPG 530 ms, MXF 290 ms, AVIF 0.8–4.8 s, 96 MP JPEG 443 ms. A file that
  produces no preview is remembered (a zero-byte marker in the cache), so it
  answers in 1–2 ms next time instead of paying the decode again; scrolling back
  over a real preview also costs 1–2 ms (memory LRU). After the visible cells,
  a background pass warms the next ~48 previews so scrolling ahead lands on
  decoded tiles.
- **Settings page**: layout, sort, order, thumbnails on/off, photo detail
  (960/1280/1600 px), fast JPEG path, thumbnail quality, video resume, timing
  strip, thumbnail-cache size and clear, reset. Values apply immediately and
  survive restarts.
- Real metadata (size, date, filesystem type, free space, read-only state).
- Image viewer, up to 96 MP. JPEG of any resolution opens at a reduced scale
  (96 MP in **0.8 s**, 12 MP in **1.1 s**), including progressive and CMYK; PNG,
  GIF, WebP, BMP, TIFF, ICO, TGA and PNM up to 24 MP; HEIC through the platform
  decoder; **AVIF through the TV's AV1 decoder** (0.8 s) **with a hidden in-app
  WebView as the rescue when that decoder fails or stalls** (see
  [AVIF fallback](#avif-fallback-the-hidden-webview)); **camera RAW** (CR2,
  NEF, ARW, DNG, ORF, RW2, …) from the JPEG preview inside the container
  (0.4 s); EXIF orientation; D-pad zoom, pan, next/previous.
- Files this TV genuinely cannot decode are named as such (10-bit H.264, 4:2:2,
  4K, DTS audio), and `tools/convert-for-tv.sh` converts them to what the panel
  plays. See `docs/COMPATIBILITY.md`.
- Text preview for `.txt`, `.md`, `.json`, `.log`, `.csv`, `.srt`, source code and
  similar: UTF-8/UTF-16 detection, paging, binary files refused with a reason.
- Video and audio playback through Media3 with the TV's hardware decoder, resume
  position, 10-second seek, sidecar `.srt/.ass/.vtt` subtitles, and a specific
  message when the TV lacks the decoder (e.g. 10-bit H.264). Measured on this
  hardware: H.264 8-bit 1–40 Mbps at 1080p60, HEVC Main10, AV1, VP9, MPEG-2/TS
  and MPEG-4 AVI all play; 10-bit/4:2:2 H.264 and 4K do not. Full table in
  `docs/MEDIA_MATRIX.md`.
- All-files-access onboarding, including the adb fallback for TVs whose Settings
  app has no such screen.

See `STATUS.md` for what is **not** built yet, with no optimism applied.

## AVIF fallback: the hidden WebView

> **Status of this change: built, run on the TCL C06, and measured.**
>
> | Part | State |
> |---|---|
> | Decoder page (`decodeAvif`, below) | Tested in desktop Chromium 158 with a 656×369 AVIF, a 4000×3000 AVIF (scaled to 1280 px), an AVIF with transparency (alpha kept), and a truncated file (clean error). Requests to any other origin were refused. |
> | `HiddenWebAvif.kt` and the four small edits | In the release APK and run on the TV. One bug had to be fixed: the page is now served by `shouldInterceptRequest` and loaded with `loadUrl`. A `loadDataWithBaseURL` load with an `https` base URL made this WebView navigate to that URL instead of using the data, so the tab sat on `chrome-error://chromewebdata/` with no scripts and every decode failed with `decodeAvif is not defined`. |
> | The TCL C06's WebView | `com.google.android.webview 158.0.8127.92` — well past the Chromium 85 AVIF minimum. |
> | Memory and speed cost on the TV | First 24 MP AVIF in a session: **7.8 s**; later ones **0.7–1.5 s**. Cost: **+52.8 MB** PSS (51.9 MB idle → 104.7 MB), and the Chromium renderer process stays resident after the WebView is destroyed. Details in [Verify on the TV](#verify-on-the-tv) and `STATUS.md`. |

### Why

The current AVIF path is: Rust (`avif-parse`) pulls the AV1 bitstream out of the
container, `c2.android.av1.decoder` decodes it through MediaCodec, and
`AvifStill.kt` converts the YUV frame to a bitmap by hand. When the codec
rejects a file, returns no frame, or never answers, the viewer shows an error
(or waits out the 20 s budget first). Android 11 has no AVIF still decoder in
`BitmapFactory`, so there is nothing after it.

Chromium's WebView decodes AVIF itself. Embedding a page in the app that loads
the file as an `<img>` works; the point of this change is to do that **inside
the app, never shown to the user**: no browser, no visible view, no network, and
the viewer still gets a normal bitmap, so zoom, pan, orientation and the photo
LRU keep working unchanged.

### Decode order

| Step | Who decodes | Notes |
|---|---|---|
| 1 | `AvifStill` (Rust container + MediaCodec) | Today's path, unchanged except the time budget drops **20 s → 4 s**, so a stuck decode hands over quickly. |
| 2 | `decodeOnPlatform` (`BitmapFactory`) | Free on this TV (it returns null at once on Android 11) and the fast path on Android 12+, which decodes AVIF natively. |
| 3 | **`HiddenWebAvif`** (new) | Chromium decodes, scales and re-encodes the picture; Kotlin turns it into a `Bitmap`. |
| 4 | Error | Names what each step said, for example `<AV1 decoder message> <WebView message>`. |

Grid and list thumbnails use the same ladder, at 320 px: the AV1 decoder when
the still is inside its 1920×1088 limit (~0.8–1.5 s cold), the hidden WebView
when it is not (~1–4.8 s cold). The YUV frame is read on a sampling grid for
previews, which takes a 1080p still from 2.1 M pixel conversions to ~0.23 M.
Each result is stored as one small JPEG, so the second visit is 1–4 ms and the
WebView is not touched again.

Order is a one-line change in `decodeAny`. If the `avif token=` logs show the
MediaCodec path is routinely slower than the WebView on your files, put
`HiddenWebAvif.decode` first.

### How the hidden WebView works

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

### Apply the change

Five edits, one new file. Nothing in Rust changes, and no Gradle dependency is
added (`android.webkit` is in the platform).

1. **New** `android/app/src/main/java/dev/vaultline/tv/core/HiddenWebAvif.kt`
   (full file below).
2. **`AvifStill.kt`**: `private const val BUDGET_MS = 20_000L` becomes
   `private const val BUDGET_MS = 4_000L`.
3. **`ImageViewer.kt`**: add `import dev.vaultline.tv.core.HiddenWebAvif`, and
   replace the `Avif` branch of `decodeAny`:

   ```kotlin
   // before
   MediaFormats.DecodeRoute.Avif -> AvifStill.decode(path, maxDim)
       ?: decodeOnPlatform(path, maxDim)
       ?: throw IllegalStateException(
           AvifStill.lastError ?: "This AVIF could not be decoded on this TV."
       )

   // after
   MediaFormats.DecodeRoute.Avif -> AvifStill.decode(path, maxDim)
       ?: decodeOnPlatform(path, maxDim)
       ?: HiddenWebAvif.decode(path, maxDim)
       ?: throw IllegalStateException(
           listOfNotNull(AvifStill.lastError, HiddenWebAvif.lastError)
               .joinToString(" ")
               .ifBlank { "This AVIF could not be decoded on this TV." }
       )
   ```

4. **`MainActivity.kt`**: right after `ThumbnailStore.init(applicationContext)`
   in `onCreate`, add `HiddenWebAvif.init(applicationContext)`, plus this
   override in the class (import `android.content.ComponentCallbacks2`) so the
   Chromium renderer is dropped under memory pressure:

   ```kotlin
   override fun onTrimMemory(level: Int) {
       super.onTrimMemory(level)
       if (level >= ComponentCallbacks2.TRIM_MEMORY_RUNNING_LOW) HiddenWebAvif.release()
   }
   ```

   (Some of the `TRIM_MEMORY_*` constants are marked deprecated from API 34.
   That is a warning, not a lint error, so `abortOnError` is not tripped.)

5. **`proguard-rules.pro`**: release builds minify, and the bridge is called by
   name from JavaScript, so keep it:

   ```
   -keepattributes JavascriptInterface
   -keepclassmembers class dev.vaultline.tv.core.HiddenWebAvif$Bridge {
       @android.webkit.JavascriptInterface <methods>;
   }
   ```

#### `HiddenWebAvif.kt`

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

### Verify on the TV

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
- [x] A file that fails MediaCodec now opens through `avif web`. The 4000×6000
      AVIF that used to stop at "This AVIF could not be decoded on this TV"
      opens at 853×1280 in **7798 ms** cold (page load ~0.9 s, AV1 decode
      2026 ms, canvas scale + WebP 3717 ms) and **1481 ms** / **673 ms** on the
      next two WebView opens in the same session.
- [x] PSS with a WebView decode finished: **104.7 MB** against **51.9 MB** with
      the app on a folder and no WebView ever created — a delta of 52.8 MB. The
      WebView is destroyed 30 s after the last decode (`avif web release` in
      logcat), but the Chromium sandboxed renderer process is still alive two
      minutes later (127 MB RSS), so the memory comes back only when Android
      reclaims that cached process, not on `destroy()`.
- [ ] A truncated AVIF shows a typed message. **It does not**, on this WebView:
      Chromium decodes whatever the file contains and shows a partial picture.
      A 2 KB head of a 2.5 MB 4000×6000 file opens in 0.7 s as a 4000×6000
      image, with no error and no hang. The 12 s decode timeout was not
      exercised by any file tried here.
- [ ] A rotated/mirrored AVIF (`irot`/`imir`) shows upright. **Not tested.**
- [x] A 10-bit AVIF opens — but through MediaCodec, not the WebView: a
      1280×720 10-bit AVIF decodes in 839 ms on the AV1 decoder. Colour against
      the JPEG of the same picture was **not** compared.
- [ ] An AVIF with transparency shows through to the black viewer background.
      **Not tested.**
- [x] Step through AVIFs with NEXT: four files stepped in one session (two
      through `avif web`, two through MediaCodec), no crash, no renderer kill.
      The folder had six AVIFs, not ten.
- [x] Nothing in `adb logcat` shows a network request, and the manifest has no
      `INTERNET` permission.

If the first decode stalls until the 8 s page timeout on this WebView, a
detached WebView is being throttled there. The fallback is to attach the same
WebView as a 1×1 px child with `alpha = 0.01f` to the activity's content view
(still invisible, but treated as on-screen). Try that only if the log shows the
page never finishing; do not do it pre-emptively. **Not needed on the TCL
C06:** the detached view loaded, decoded and answered; the one stall seen there
was the `chrome-error://chromewebdata/` load bug described above.

### Limits, stated plainly

- The WebView path is a **rescue**, not a faster path. Worst case for a file
  that defeats both decoders is about 4 s (MediaCodec) + the WebView cold start
  + its own timeouts (8 s page, 12 s decode) before the error appears.
- Cold start of the first WebView in a session also pays the WebView provider's
  load: measured 7798 ms for the first 24 MP AVIF against 673–1481 ms for the
  next two in the same session.
- Re-encoding goes through WebP at quality 0.92, so the picture the viewer shows
  is the decoded AVIF re-compressed once. Raise `WEBP_QUALITY` toward `1.0` if
  that shows on a gradient; the cost is bytes through the JavaScript bridge.
- Animated AVIF shows its first frame, as the MediaCodec path does.
- AVIF thumbnails stay off. A WebView per grid cell on 939 MB of RAM is not
  something to enable without the measurements above.

## Build and install

Requirements: Rust stable with the three Android targets, NDK 26.1, Android SDK
34, JDK 17, adb, and a connected TV.

```bash
# one command: Rust core -> signed release APK
./tools/build.sh

# build, install, launch, screenshot on the TV
ANDROID_SERIAL=192.168.0.9:5555 ./tools/run.sh
```

Useful environment variables:

| Variable | Meaning |
|---|---|
| `TARGETS` | Space-separated ABIs, default `armeabi-v7a arm64-v8a x86_64` |
| `ANDROID_SERIAL` | adb serial of the TV |
| `ANDROID_NDK_HOME` | NDK path if not under the default SDK |

The dev keystore is intentionally **not** committed. Create it once (the build
reads it from `android/app/vaultline-dev.jks`):

```bash
keytool -genkeypair -keystore android/app/vaultline-dev.jks \
  -storepass vaultline -keypass vaultline -alias vaultline \
  -keyalg RSA -keysize 2048 -validity 10000 -dname "CN=Vaultline Dev"
```

The first install needs storage access:

```bash
adb shell appops set --uid dev.vaultline.tv MANAGE_EXTERNAL_STORAGE allow
```

The app also offers a setup screen that tries the system settings route first.

Open a folder directly (used by QA and deep links):

```bash
adb shell am start -n dev.vaultline.tv/.MainActivity --es path /storage/3410D3CE10D394E8
```

## Compatibility

Some videos and audio do not play because the TV has no decoder for that
stream: 10-bit H.264 (High 10), **High 4:2:2 ("High 122")**, anything above
1080p, DTS/TrueHD audio, and WMV/RealMedia containers. The app names the stream
at fault and, for High 4:2:2/4:4:4, prints the conversion command to run.

Playing them on the TV itself is not possible. The hardware decoder is 8-bit
4:2:0 only, and a software decoder cannot keep up on one ARMv7 core with 939 MB
of RAM (1080p50 4:2:2 10-bit is typically 50-150 Mbps). Conversion therefore
runs on any machine with ffmpeg (PC, Mac, Linux, Termux):

```bash
tools/convert-for-tv.sh movie.mkv           # -> movie.tv.mp4
tools/convert-for-tv.sh movie.mkv out.mp4   # explicit output name
tools/convert-for-tv.sh /path/to/folder     # every video in the folder
HW=1 tools/convert-for-tv.sh clip.mxf       # GPU encoder if available (faster)
PRESET=fast CRF=21 tools/convert-for-tv.sh long.mkv   # speed/quality knobs
```

Output is **H.264 High, 8-bit 4:2:0, at most 1920x1080, original frame rate
kept, BT.709 colour tags kept, AAC stereo**, with the index at the front of the
MP4. Already-converted `*.tv.mp4` files are skipped, and existing outputs are
never overwritten. Copy the result to the TV or USB stick and open it as usual.

Verified: a 1080p50 High 4:2:2 10-bit file converts to High / yuv420p /
1920x1080 / 50 fps. 10-bit H.264 and 4K files were verified playing on the TV
after conversion. Full reasoning in `docs/COMPATIBILITY.md`, measured matrix in
`docs/MEDIA_MATRIX.md`.

## Tests and benchmarks

```bash
cargo test --workspace          # host unit tests (sort, classify, errors, sizes)
cargo clippy --workspace -- -D warnings
```

Both image decoders timed on the same file (used to choose the fast path):

```bash
adb shell am start -n dev.vaultline.tv/.MainActivity \
  --es benchimg /sdcard/Android/data/dev.vaultline.tv/files/MediaTest/img_100mp.jpg \
  --es token bench1
adb logcat -d | grep "benchimg token=bench1"
```

Thumbnail pipeline timing, cold pass + warm pass, one log line per file:

```bash
adb shell am start -n dev.vaultline.tv/.MainActivity \
  --es thumbs /sdcard/Android/data/dev.vaultline.tv/files/ThumbTest --es token t1
adb logcat -d | grep "thumb token=t1"
```

On-device listing benchmark (runs the real core on the TV, including FUSE/NTFS):

```bash
cargo ndk --platform 29 -t armv7-linux-androideabi build --release --bin vaultline-bench
adb push target/armv7-linux-androideabi/release/vaultline-bench /data/local/tmp/
adb shell chmod 755 /data/local/tmp/vaultline-bench
adb shell /data/local/tmp/vaultline-bench /sdcard/Android/data/dev.vaultline.tv/files/bench10k 7
```

## Layout

```
crates/
  vaultline-vfs/    VirtualFs trait + OS-backed implementation, mount fs type
  vaultline-fs/     classify, natural sort, listing, search, size formatting
  vaultline-image/  bounded image decode, RAW preview extraction, AVIF container
  vaultline-ffi/    the only JNI surface, panic-contained
  vaultline-bench/  on-device benchmark binary
android/app/        Kotlin shell: Activity, storage, Media3, Compose UI
                    (AvifStill.kt drives the platform AV1 decoder;
                     HiddenWebAvif.kt is the hidden in-app WebView that rescues
                     AVIFs the AV1 decoder cannot open;
                     ThumbnailStore.kt is the memory + disk preview cache;
                     SettingsScreen.kt / ActionBar.kt are the new UI surfaces)
docs/               device report, ADRs, MEDIA_MATRIX, COMPATIBILITY
recon/              raw device dumps and TV screenshots
tools/              build.sh, run.sh, convert-for-tv.sh, matrix.sh,
                    make_images.py, make_raw.py,
                    check_grid_pixels.py (verifies previews in a screenshot)
```

## Licensing

Apache-2.0 for this repository. Third-party notices and patent caveats are in
`NOTICE.md`.
