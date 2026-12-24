-keep class fun.katube.rust.MainActivity { *; }
-keep class fun.katube.rust.NativeBridge {
    public static native <methods>;
}
-keepclassmembers class fun.katube.rust.NativeBridge {
    public static <methods>;
}
-keep class fun.katube.rust.MainActivity$AndroidHost { *; }
-keep class fun.katube.rust.RecordingService { *; }
-keep class fun.katube.rust.AudioRecorderEngine { *; }
-keepclassmembers class * {
    @android.webkit.JavascriptInterface <methods>;
}
-keep class fun.katube.rust.NewPipeSearch {
    public static void init();
    public static java.lang.String searchJson(java.lang.String);
}
-keep class fun.katube.rust.HttpUrlDownloader { *; }
-keep class org.schabi.newpipe.extractor.** { *; }
-keep class org.mozilla.javascript.** { *; }
-keep class org.jsoup.** { *; }
-keep class com.grack.nanojson.** { *; }
-dontwarn org.mozilla.javascript.**
-dontwarn org.jsoup.**
-dontwarn com.grack.nanojson.**
-dontwarn kotlin.**
-dontwarn org.codehaus.**
-dontwarn javax.annotation.**
