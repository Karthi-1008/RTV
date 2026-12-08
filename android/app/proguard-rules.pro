# JNI resolution happens by symbol name baked into the Rust .so, so the Kotlin
# class name and its native method names are part of the ABI. Renaming either
# breaks the app at runtime, silently, on the TV only.
-keep class dev.vaultline.core.NativeBridge { *; }
-keepclasseswithmembernames class * { native <methods>; }

# The AVIF fallback's bridge is called by name from JavaScript in the hidden
# WebView page, so R8 must not rename its methods away.
-keepattributes JavascriptInterface
-keepclassmembers class dev.vaultline.tv.core.HiddenWebAvif$Bridge {
    @android.webkit.JavascriptInterface <methods>;
}

# The viewer page calls this bridge by name too.
-keepclassmembers class dev.vaultline.tv.core.WebPhoto$Bridge {
    @android.webkit.JavascriptInterface <methods>;
}

# Compose keeps its own consumer rules; nothing else is reflected over.
-dontwarn org.jetbrains.annotations.**
