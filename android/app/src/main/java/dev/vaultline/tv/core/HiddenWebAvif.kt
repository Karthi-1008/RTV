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
                MediaFormats.mimeOf(pending.file.path),
                null,
                200,
                "OK",
                mapOf("Cache-Control" to "no-store"),
                MediaFormats.openForWeb(pending.file.path),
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
