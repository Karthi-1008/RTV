# JNI resolution happens by symbol name baked into the Rust .so, so the Kotlin
# class name and its native method names are part of the ABI. Renaming either
# breaks the app at runtime, silently, on the TV only.
-keep class dev.vaultline.core.NativeBridge { *; }
-keepclasseswithmembernames class * { native <methods>; }

# Compose keeps its own consumer rules; nothing else is reflected over.
-dontwarn org.jetbrains.annotations.**
