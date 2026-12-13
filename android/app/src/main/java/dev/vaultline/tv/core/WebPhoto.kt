package dev.vaultline.tv.core

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Color
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import android.webkit.ConsoleMessage
import android.webkit.JavascriptInterface
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import java.io.ByteArrayInputStream
import java.io.File
import java.io.FileInputStream
import java.io.IOException

/**
 * Full-screen AVIF stills, shown by a WebView `<img>`.
 *
 * This is the AVIF-Gallery approach: a page that is nothing but a black,
 * flex-centred `<img>` with `object-fit: contain`, pointed at the file. The
 * browser's own AVIF decoder does the work, so nothing is decoded, scaled and
 * re-encoded by us. The canvas → WebP → base64 → Bitmap round trip that used to
 * follow the decode is gone, and with it the AV1 decoder's 1920x1088 ceiling:
 * the 4000x6000 sample that took 7.8 s now lands on screen in about a second
 * and a half, because the only steps left are "read the file" and "paint it".
 *
 * The file is handed to the page the same way the page itself is served, by
 * [serve] answering the image request straight from a file descriptor, so the
 * bytes never cross the JavaScript bridge.
 *
 * [show], [setTransform], [detach] and [release] post to the main thread; the
 * rest is main-thread only.
 */
object WebPhoto {
    private const val HOST = "photo.vaultline.invalid" // .invalid never resolves
    private const val ORIGIN = "https://$HOST"

    /** How long one picture may take before the viewer is told it failed. */
    private const val SHOW_TIMEOUT_MS = 20_000L
    private const val IDLE_RELEASE_MS = 20_000L

    /** Where a page event goes while the viewer is open. Main thread. */
    interface Listener {
        fun onLoaded(width: Int, height: Int, ms: Long)
        fun onFailed(message: String)
    }

    /**
     * The gallery page, near enough verbatim: black page, one image sized to
     * the viewport and letterboxed with `object-fit: contain`.
     */
    private val pageHtml = """
        <!doctype html>
        <html>
        <head>
        <meta charset="utf-8">
        <meta name="viewport" content="width=device-width, initial-scale=1, user-scalable=no">
        <meta http-equiv="Content-Security-Policy"
              content="default-src 'none'; img-src $ORIGIN; script-src 'unsafe-inline'; style-src 'unsafe-inline'">
        <style>
          html, body { margin: 0; background: #000; overflow: hidden; }
          #viewer {
            position: fixed; top: 0; right: 0; bottom: 0; left: 0;
            overflow: hidden;
          }
          /* The box is sized in pixels by fit(): on this WebView both a
             percentage height and 100vh collapsed the image to zero height, so
             it decoded and then painted nothing. */
          #img {
            position: absolute; top: 0; left: 0;
            object-fit: contain;
            display: block;
            transform-origin: center center;
          }
        </style>
        </head>
        <body>
        <div id="viewer"><img id="img" alt=""></div>
        <script>
        var img = document.getElementById('img');
        var box = document.getElementById('viewer');

        function fit() {
          var w = box.clientWidth || window.innerWidth;
          var h = box.clientHeight || window.innerHeight;
          if (w > 0 && h > 0) {
            img.style.width = w + 'px';
            img.style.height = h + 'px';
          }
        }
        window.addEventListener('resize', fit);

        img.addEventListener('load', function () {
          if (!img.naturalWidth || !img.naturalHeight) {
            Photo.failed('The file was read, but it holds no picture.');
            return;
          }
          Photo.loaded(img.naturalWidth, img.naturalHeight);
        });
        img.addEventListener('error', function () {
          Photo.failed('Chromium could not decode this picture.');
        });

        function showImage(src) {
          fit();
          if (img.getAttribute('src') === src && img.complete && img.naturalWidth) {
            Photo.loaded(img.naturalWidth, img.naturalHeight);
            return;
          }
          img.src = src;
        }

        function setTransform(z, x, y) {
          img.style.transform =
            'translate3d(' + x + 'px,' + y + 'px,0) scale(' + z + ')';
        }
        </script>
        </body>
        </html>
    """.trimIndent()

    private val main = Handler(Looper.getMainLooper())
    private val idleRelease = Runnable { destroy(force = false) }

    @Volatile private var appContext: Context? = null

    /** Set by the viewer while it is on screen. */
    @Volatile var listener: Listener? = null

    /** Why the last shown picture failed, if it did. */
    @Volatile var lastError: String? = null
        private set

    private var webView: WebView? = null      // main thread only
    private var pageLoaded = false
    private var attached = false
    private var currentId: String? = null
    private var currentPath: String? = null
    private var showStarted = 0L
    private var showFinished = false
    private val transform = floatArrayOf(1f, 0f, 0f)

    private val showTimeout = Runnable {
        if (currentId != null && !showFinished) {
            lastError = "The WebView did not finish this picture within " +
                "${SHOW_TIMEOUT_MS / 1000} s."
            Log.w("Vaultline", "image web timeout path=$currentPath")
            listener?.onFailed(lastError!!)
        }
    }

    fun init(context: Context) {
        appContext = context.applicationContext
    }

    /**
     * The one WebView, created on first use. Main thread. Null when this TV has
     * no usable WebView, with the reason in [lastError].
     */
    @SuppressLint("SetJavaScriptEnabled") // our own page only; every other request is refused
    fun view(context: Context): WebView? {
        attached = true
        main.removeCallbacks(idleRelease)
        webView?.let { return it }
        return try {
            val created = WebView(context)
            created.setBackgroundColor(Color.BLACK)
            // D-pad stays in the Compose viewer: the WebView must never take
            // focus, and pinch/zoom would fight the viewer's own zoom.
            created.isFocusable = false
            created.isFocusableInTouchMode = false
            created.descendantFocusability = android.view.ViewGroup.FOCUS_BLOCK_DESCENDANTS
            created.settings.apply {
                javaScriptEnabled = true
                allowFileAccess = false
                allowContentAccess = false
                domStorageEnabled = false
                cacheMode = WebSettings.LOAD_NO_CACHE
                safeBrowsingEnabled = false
                setSupportZoom(false)
                builtInZoomControls = false
                displayZoomControls = false
                mediaPlaybackRequiresUserGesture = true
                // The picture is the content; nothing should scroll or bounce.
                useWideViewPort = false
                loadWithOverviewMode = false
            }
            created.setRendererPriorityPolicy(WebView.RENDERER_PRIORITY_IMPORTANT, false)
            created.addJavascriptInterface(Bridge, "Photo")
            created.webChromeClient = object : WebChromeClient() {
                override fun onConsoleMessage(message: ConsoleMessage): Boolean {
                    Log.i(
                        "Vaultline",
                        "image web console ${message.messageLevel()}: ${message.message()} " +
                            "@${message.lineNumber()}",
                    )
                    return true
                }
            }
            created.webViewClient = object : WebViewClient() {
                override fun onPageFinished(view: WebView, url: String?) {
                    pageLoaded = true
                    Log.i(
                        "Vaultline",
                        "image web ready provider=${WebView.getCurrentWebViewPackage()?.let { "${it.packageName} ${it.versionName}" }}",
                    )
                    dispatch()
                }

                override fun shouldInterceptRequest(
                    view: WebView,
                    request: WebResourceRequest,
                ): WebResourceResponse = serve(request)

                override fun onRenderProcessGone(
                    view: WebView,
                    detail: RenderProcessGoneDetail,
                ): Boolean {
                    fail("The WebView's renderer was stopped (low memory?).")
                    destroy(force = true)
                    return true // handled: without this the whole app is killed
                }
            }
            webView = created
            // The page is served by [serve], not passed inline: a data load with
            // an https base URL makes this WebView navigate to that URL instead,
            // and it ends up on Chromium's network error page with no scripts.
            created.loadUrl("$ORIGIN/")
            // One Chromium renderer at a time on a 1 GB TV: the grid's headless
            // AVIF previews can be rebuilt later, the picture on screen cannot.
            HiddenWebAvif.release()
            created
        } catch (t: Throwable) {
            lastError = "This TV has no usable WebView (${t.javaClass.simpleName})."
            webView = null
            null
        }
    }

    /** Shows [path] on the page. Safe from any thread; the call itself is posted. */
    fun show(path: String) {
        main.post {
            val file = File(path)
            if (!file.isFile || !file.canRead()) {
                fail("This file cannot be read.")
                return@post
            }
            currentId = idOf(file)
            currentPath = path
            showStarted = SystemClock.elapsedRealtime()
            showFinished = false
            lastError = null
            main.removeCallbacks(showTimeout)
            main.postDelayed(showTimeout, SHOW_TIMEOUT_MS)
            dispatch()
        }
    }

    /** Zoom and pan, applied to the `<img>` itself so the page clips the overflow. */
    fun setTransform(zoom: Float, panX: Float, panY: Float) {
        main.post {
            transform[0] = zoom
            transform[1] = panX
            transform[2] = panY
            applyTransform()
        }
    }

    /** Called when the viewer leaves the screen; drops the renderer after a pause. */
    fun detach() {
        attached = false
        main.removeCallbacks(idleRelease)
        main.postDelayed(idleRelease, IDLE_RELEASE_MS)
    }

    /** Drops the WebView and its Chromium renderer now. Safe from any thread. */
    fun release() {
        main.post { destroy(force = true) }
    }

    private fun dispatch() {
        val view = webView ?: return
        val id = currentId ?: return
        if (!pageLoaded) return
        main.removeCallbacks(showTimeout)
        main.postDelayed(showTimeout, SHOW_TIMEOUT_MS)
        view.evaluateJavascript("fit(); showImage('/file/$id')", null)
        applyTransform()
    }

    private fun applyTransform() {
        val view = webView ?: return
        if (!pageLoaded) return
        view.evaluateJavascript(
            "setTransform(${transform[0]}, ${transform[1]}, ${transform[2]})",
            null,
        )
    }

    private fun fail(message: String) {
        lastError = message
        showFinished = true
        main.removeCallbacks(showTimeout)
        Log.w("Vaultline", "image web failed path=$currentPath why=$message")
        listener?.onFailed(message)
    }

    /** The page and the current picture, only as GET, only on our own host. Else 404. */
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
        val id = currentId ?: return refuse()
        val path = currentPath ?: return refuse()
        if (url.path != "/file/$id") return refuse()
        return try {
            WebResourceResponse(
                MediaFormats.mimeOf(path),
                null,
                200,
                "OK",
                // A short life lets Chromium keep the decoded picture while the
                // viewer steps back to it, without pinning a 24 MP image in its
                // cache for the rest of the session.
                mapOf("Cache-Control" to "max-age=30"),
                MediaFormats.openForWeb(path),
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

    /** Stable per file, so returning to a picture can come from the page's cache. */
    private fun idOf(file: File): String = Integer.toHexString(file.absolutePath.hashCode())

    private fun destroy(force: Boolean) {
        main.removeCallbacks(idleRelease)
        main.removeCallbacks(showTimeout)
        if (attached && !force) return
        val old = webView ?: return
        webView = null
        pageLoaded = false
        currentId = null
        currentPath = null
        Log.i("Vaultline", "image web release")
        runCatching {
            old.stopLoading()
            old.removeJavascriptInterface("Photo")
            (old.parent as? android.view.ViewGroup)?.removeView(old)
            old.destroy()
        }
    }

    /** Called by the page. Runs on a WebView thread, so it takes no state. */
    object Bridge {
        @JavascriptInterface
        fun loaded(width: Int, height: Int) {
            main.post {
                if (showFinished || currentId == null) return@post
                showFinished = true
                main.removeCallbacks(showTimeout)
                val ms = SystemClock.elapsedRealtime() - showStarted
                Log.i(
                    "Vaultline",
                    "image web path=$currentPath src=${width}x$height ms=$ms",
                )
                listener?.onLoaded(width, height, ms)
            }
        }

        @JavascriptInterface
        fun failed(message: String) {
            main.post { fail(message) }
        }
    }
}
