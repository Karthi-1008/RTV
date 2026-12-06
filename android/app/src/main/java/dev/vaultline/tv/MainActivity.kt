package dev.vaultline.tv

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.lifecycle.lifecycleScope
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import dev.vaultline.tv.core.ImageBench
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
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        repo = StorageRepository(applicationContext)
        allFilesGranted.value = repo.hasAllFiles()

        intent.getStringExtra(EXTRA_BENCH_IMG)?.let { path ->
            val token = intent.getStringExtra(EXTRA_TOKEN).orEmpty()
            lifecycleScope.launch(Dispatchers.IO) { ImageBench.run(path, token, 1280) }
        }

        setContent {
            Box(Modifier.fillMaxSize().background(Vault.Bg)) {
                val granted by allFilesGranted
                if (granted) {
                    BrowserScreen(
                        repo = repo,
                        initialPath = intent.getStringExtra(EXTRA_PATH)
                            ?: intent.getStringExtra(EXTRA_PLAY)?.substringBeforeLast('/'),
                        initialPlay = intent.getStringExtra(EXTRA_PLAY),
                        sessionToken = intent.getStringExtra(EXTRA_TOKEN).orEmpty(),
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

    override fun onResume() {
        super.onResume()
        if (::repo.isInitialized) {
            allFilesGranted.value = repo.hasAllFiles()
        }
    }
}
