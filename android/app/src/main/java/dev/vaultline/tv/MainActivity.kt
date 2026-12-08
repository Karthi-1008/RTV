package dev.vaultline.tv

import android.content.ComponentCallbacks2
import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.lifecycle.lifecycleScope
import dev.vaultline.tv.core.HiddenWebAvif
import dev.vaultline.tv.core.ImageBench
import dev.vaultline.tv.core.ThumbBench
import dev.vaultline.tv.core.ThumbnailStore
import dev.vaultline.tv.data.SettingsStore
import dev.vaultline.tv.data.StorageRepository
import dev.vaultline.tv.ui.BrowserScreen
import dev.vaultline.tv.ui.OnboardingScreen
import dev.vaultline.tv.ui.Vault
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch

class MainActivity : ComponentActivity() {
    private val allFilesGranted = mutableStateOf(false)
    private lateinit var repo: StorageRepository

    companion object {
        /** `am start --es path <dir>` opens straight into a folder; used by QA. */
        const val EXTRA_PATH = "path"

        /** `am start --es play <file>` opens one file directly; used by QA. */
        const val EXTRA_PLAY = "play"

        /** Optional per-launch token, echoed in logs so QA runs cannot mix up files. */
        const val EXTRA_TOKEN = "token"

        /** `am start --es benchimg <file>` times both image decoders; used by QA. */
        const val EXTRA_BENCH_IMG = "benchimg"

        /** `am start --es thumbs <dir>` times the thumbnail pipeline; used by QA. */
        const val EXTRA_THUMBS = "thumbs"

        /** `am start --es screen settings` opens the settings page; used by QA. */
        const val EXTRA_SCREEN = "screen"
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        repo = StorageRepository(applicationContext)
        ThumbnailStore.init(applicationContext)
        HiddenWebAvif.init(applicationContext)
        val settings = SettingsStore(applicationContext)
        allFilesGranted.value = repo.hasAllFiles()

        intent.getStringExtra(EXTRA_BENCH_IMG)?.let { path ->
            val token = intent.getStringExtra(EXTRA_TOKEN).orEmpty()
            lifecycleScope.launch(Dispatchers.IO) { ImageBench.run(path, token, 1280) }
        }

        intent.getStringExtra(EXTRA_THUMBS)?.let { path ->
            val token = intent.getStringExtra(EXTRA_TOKEN).orEmpty()
            lifecycleScope.launch { ThumbBench.run(path, token) }
        }

        val openSettings = intent.getStringExtra(EXTRA_SCREEN) == "settings"

        setContent {
            Box(Modifier.fillMaxSize().background(Vault.Bg)) {
                val granted by allFilesGranted
                if (granted) {
                    BrowserScreen(
                        repo = repo,
                        settings = settings,
                        initialPath = intent.getStringExtra(EXTRA_PATH)
                            ?: intent.getStringExtra(EXTRA_PLAY)?.substringBeforeLast('/'),
                        initialPlay = intent.getStringExtra(EXTRA_PLAY),
                        sessionToken = intent.getStringExtra(EXTRA_TOKEN).orEmpty(),
                        openSettingsOnStart = openSettings,
                        onExit = { finish() },
                    )
                } else {
                    OnboardingScreen(
                        repo = repo,
                        onRecheck = { allFilesGranted.value = repo.hasAllFiles() },
                        onExit = { finish() },
                    )
                }
            }
        }
    }

    /**
     * `singleTask` keeps this activity alive, so a second `am start --es play`
     * (or an "open with" intent) used to be delivered to the same instance and
     * silently ignored. Recreating applies the new extras.
     */
    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        recreate()
    }

    /** Drops the hidden AVIF WebView's Chromium renderer under memory pressure. */
    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        if (level >= ComponentCallbacks2.TRIM_MEMORY_RUNNING_LOW) HiddenWebAvif.release()
    }

    override fun onResume() {
        super.onResume()
        if (::repo.isInitialized) {
            allFilesGranted.value = repo.hasAllFiles()
        }
    }
}
