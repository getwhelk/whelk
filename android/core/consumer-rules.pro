# Rules every consumer of :core inherits.
#
# These are not optional hygiene: each one names something reached only by
# reflection or by JNI, which R8 cannot see and will therefore remove. The
# failure mode is a release build that assembles green and crashes on launch, so
# the rules live here, next to the dependency that needs them, rather than in the
# app's own file where they would be easy to lose.

# JNA resolves these by name at runtime. UniFFI's generated bindings are a JNA
# Library interface plus Structure subclasses, so stripping or renaming any of it
# breaks the whole FFI, which is the app's entire connection to whelk-record.
-keep class com.sun.jna.** { *; }
-keepclassmembers class * extends com.sun.jna.** { public *; }
-keep class * implements com.sun.jna.Library { *; }
-keep class * extends com.sun.jna.Structure { *; }
-keep class uniffi.whelk_core.** { *; }
-keep class uniffi.whelk_record.** { *; }

# JNA is a desktop library that also runs on Android, so it carries AWT
# interop (`Native$AWT`) referencing classes Android does not have. R8 fails
# the build on those references rather than warning, and the code is
# unreachable here: nothing in this app touches AWT. Without this line the
# very first signed release build fails, while every debug build passes.
-dontwarn java.awt.**

# kotlinx.serialization generates a `Companion.serializer()` per @Serializable
# type and looks it up reflectively. The wire contract is decoded through these,
# so a stripped serializer is an unreadable log.
-keepattributes *Annotation*, InnerClasses
-dontnote kotlinx.serialization.**
-keepclassmembers @kotlinx.serialization.Serializable class ** {
    *** Companion;
    *** INSTANCE;
    kotlinx.serialization.KSerializer serializer(...);
}
-keepclasseswithmembers class ** {
    public static ** INSTANCE;
    kotlinx.serialization.KSerializer serializer(...);
}
