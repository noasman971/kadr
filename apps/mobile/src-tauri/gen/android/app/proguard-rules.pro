# Add project specific ProGuard rules here.
# You can control the set of applied configuration files using the
# proguardFiles setting in build.gradle.
#
# For more details, see
#   http://developer.android.com/guide/developing/tools/proguard.html

# If your project uses WebView with JS, uncomment the following
# and specify the fully qualified class name to the JavaScript interface
# class:
#-keepclassmembers class fqcn.of.javascript.interface.for.webview {
#   public *;
#}

# Uncomment this to preserve the line number information for
# debugging stack traces.
#-keepattributes SourceFile,LineNumberTable

# If you keep the line number information, uncomment this to
# hide the original source file name.
#-renamesourcefileattribute SourceFile

# What the page calls by name on the objects it is given (HapticFeedback.kt, PhoneScreen.kt,
# ScreenEdges.kt).
-keepclassmembers class org.kadr.mobile.** {
  @android.webkit.JavascriptInterface <methods>;
}

# NewPipeExtractor reads YouTube's pages (VideoPagePlugin.kt). It runs YouTube's own script with
# Rhino, which finds its classes by their names, and reads YouTube's binary messages with
# protobuf, which finds their fields by name.
-keep class org.mozilla.javascript.** { *; }
-keep class org.mozilla.classfile.ClassFileWriter
-keepclassmembers class * extends com.google.protobuf.GeneratedMessageLite {
  <fields>;
}
# Parts of Java that Android lacks, for uses of these libraries that Kadr has not.
-dontwarn java.beans.**
-dontwarn javax.script.**
-dontwarn jdk.dynalink.**
-dontwarn com.google.re2j.**
-dontwarn javax.annotation.**
-dontwarn org.mozilla.javascript.tools.**
