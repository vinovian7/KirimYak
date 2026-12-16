#!/usr/bin/env python3
"""Configure generated Tauri v2 Android project for crash-free release builds and full file access."""

from pathlib import Path
import re

ANDROID_DIR = Path("src-tauri/gen/android")
GRADLE_FILE = ANDROID_DIR / "app" / "build.gradle.kts"
PROGUARD_FILE = ANDROID_DIR / "app" / "proguard-rules.pro"
MANIFEST_FILE = ANDROID_DIR / "app" / "src" / "main" / "AndroidManifest.xml"
MAIN_ACTIVITY_FILE = (
    ANDROID_DIR
    / "app"
    / "src"
    / "main"
    / "java"
    / "com"
    / "vinovian7"
    / "kirimyak"
    / "MainActivity.kt"
)


def find_release_block(content: str) -> tuple[int, int]:
    """Return (open_brace_end, close_brace_start) for getByName("release") { ... }."""
    match = re.search(r'getByName\("release"\)\s*\{', content)
    if not match:
        raise RuntimeError('Could not locate getByName("release") block in build.gradle.kts')

    depth = 1
    idx = match.end()
    while idx < len(content) and depth > 0:
        ch = content[idx]
        if ch == "{":
            depth += 1
        elif ch == "}":
            depth -= 1
            if depth == 0:
                return match.end(), idx
        idx += 1
    raise RuntimeError('Unclosed getByName("release") block in build.gradle.kts')


def configure_gradle() -> None:
    content = GRADLE_FILE.read_text(encoding="utf-8")
    body_start, body_end = find_release_block(content)
    body = content[body_start:body_end]

    if "signingConfig" not in body:
        body = '\n            signingConfig = signingConfigs.getByName("debug")' + body

    if re.search(r"isMinifyEnabled\s*=\s*\w+", body):
        body = re.sub(r"isMinifyEnabled\s*=\s*\w+", "isMinifyEnabled = false", body)
    else:
        body = "\n            isMinifyEnabled = false" + body

    if re.search(r"isShrinkResources\s*=\s*\w+", body):
        body = re.sub(r"isShrinkResources\s*=\s*\w+", "isShrinkResources = false", body)
    else:
        body = "\n            isShrinkResources = false" + body

    updated = content[:body_start] + body + content[body_end:]
    GRADLE_FILE.write_text(updated, encoding="utf-8")
    print(f"Updated {GRADLE_FILE}")


def configure_proguard() -> None:
    rules = """
# KirimYak Tauri v2, JNI & WebView JS bridge keep rules
-keep class app.tauri.** { *; }
-keep class com.plugin.** { *; }
-keep class com.vinovian7.kirimyak.** { *; }
-keepclassmembers class * {
    @app.tauri.annotation.Command *;
}
-keepclassmembers class * {
    @app.tauri.annotation.TauriPlugin *;
}
-keepclassmembers class * {
    @android.webkit.JavascriptInterface <methods>;
}
-keepattributes *Annotation*,Signature,InnerClasses,EnclosingMethod
""".lstrip()

    existing = PROGUARD_FILE.read_text(encoding="utf-8") if PROGUARD_FILE.exists() else ""
    if "@android.webkit.JavascriptInterface" not in existing:
        separator = "\n" if existing and not existing.endswith("\n") else ""
        PROGUARD_FILE.write_text(existing + separator + rules, encoding="utf-8")
        print(f"Updated {PROGUARD_FILE}")


def configure_manifest() -> None:
    content = MANIFEST_FILE.read_text(encoding="utf-8")

    permissions = [
        ("android.permission.INTERNET", '<uses-permission android:name="android.permission.INTERNET" />'),
        ("android.permission.ACCESS_NETWORK_STATE", '<uses-permission android:name="android.permission.ACCESS_NETWORK_STATE" />'),
        ("android.permission.ACCESS_WIFI_STATE", '<uses-permission android:name="android.permission.ACCESS_WIFI_STATE" />'),
        ("android.permission.CHANGE_WIFI_MULTICAST_STATE", '<uses-permission android:name="android.permission.CHANGE_WIFI_MULTICAST_STATE" />'),
        (
            "android.permission.READ_EXTERNAL_STORAGE",
            '<uses-permission android:name="android.permission.READ_EXTERNAL_STORAGE" android:maxSdkVersion="32" />',
        ),
        (
            "android.permission.WRITE_EXTERNAL_STORAGE",
            '<uses-permission android:name="android.permission.WRITE_EXTERNAL_STORAGE" android:maxSdkVersion="29" />',
        ),
        (
            "android.permission.MANAGE_EXTERNAL_STORAGE",
            '<uses-permission android:name="android.permission.MANAGE_EXTERNAL_STORAGE" />',
        ),
        ("android.permission.READ_MEDIA_IMAGES", '<uses-permission android:name="android.permission.READ_MEDIA_IMAGES" />'),
        ("android.permission.READ_MEDIA_VIDEO", '<uses-permission android:name="android.permission.READ_MEDIA_VIDEO" />'),
        ("android.permission.READ_MEDIA_AUDIO", '<uses-permission android:name="android.permission.READ_MEDIA_AUDIO" />'),
        (
            "android.permission.BLUETOOTH",
            '<uses-permission android:name="android.permission.BLUETOOTH" android:maxSdkVersion="30" />',
        ),
        (
            "android.permission.BLUETOOTH_ADMIN",
            '<uses-permission android:name="android.permission.BLUETOOTH_ADMIN" android:maxSdkVersion="30" />',
        ),
        ("android.permission.BLUETOOTH_SCAN", '<uses-permission android:name="android.permission.BLUETOOTH_SCAN" />'),
        ("android.permission.BLUETOOTH_CONNECT", '<uses-permission android:name="android.permission.BLUETOOTH_CONNECT" />'),
        ("android.permission.BLUETOOTH_ADVERTISE", '<uses-permission android:name="android.permission.BLUETOOTH_ADVERTISE" />'),
    ]

    missing_tags = [tag for perm, tag in permissions if perm not in content]
    if missing_tags:
        insert_block = "\n    ".join(missing_tags)
        if "<application" in content:
            content = content.replace("<application", f"    {insert_block}\n\n    <application", 1)
        else:
            content = content.replace("</manifest>", f"    {insert_block}\n</manifest>", 1)

    if "android:usesCleartextTraffic" in content:
        content = re.sub(
            r'android:usesCleartextTraffic="[^"]*"',
            'android:usesCleartextTraffic="true"',
            content,
        )
    else:
        content = content.replace("<application", '<application\n        android:usesCleartextTraffic="true"', 1)

    if "android:requestLegacyExternalStorage" not in content:
        content = content.replace(
            "<application",
            '<application\n        android:requestLegacyExternalStorage="true"',
            1,
        )

    MANIFEST_FILE.write_text(content, encoding="utf-8")
    print(f"Updated {MANIFEST_FILE}")


def configure_main_activity() -> None:
    MAIN_ACTIVITY_FILE.parent.mkdir(parents=True, exist_ok=True)
    kotlin_source = """package com.vinovian7.kirimyak

import android.Manifest
import android.app.AlertDialog
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.Settings
import android.webkit.JavascriptInterface
import android.webkit.WebView
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat

class MainActivity : TauriActivity() {
    companion object {
        private const val REQ_LEGACY_STORAGE = 1001
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (!hasAllFilesAccess()) {
            promptStoragePermission(showRationaleDialog = true)
        }
    }

    override fun onWebViewCreate(webView: WebView) {
        super.onWebViewCreate(webView)
        webView.addJavascriptInterface(KirimYakAndroidBridge(), "KirimYakAndroid")
    }

    private fun hasAllFilesAccess(): Boolean {
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            Environment.isExternalStorageManager()
        } else {
            val readGranted = ContextCompat.checkSelfPermission(
                this,
                Manifest.permission.READ_EXTERNAL_STORAGE
            ) == PackageManager.PERMISSION_GRANTED
            readGranted
        }
    }

    private fun openAllFilesSettings() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            try {
                val intent = Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION).apply {
                    data = Uri.parse("package:$packageName")
                }
                startActivity(intent)
            } catch (_: Exception) {
                startActivity(Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION))
            }
        }
    }

    private fun promptStoragePermission(showRationaleDialog: Boolean) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            if (!showRationaleDialog) {
                openAllFilesSettings()
                return
            }
            AlertDialog.Builder(this)
                .setTitle("Izin Akses File Diperlukan")
                .setMessage(
                    "Agar KirimYak dapat membaca dan membagikan semua jenis file (bukan hanya folder) dari Download atau Dokumen, aktifkan izin \\"Akses semua file\\" untuk KirimYak."
                )
                .setPositiveButton("Buka Pengaturan") { _, _ ->
                    openAllFilesSettings()
                }
                .setNegativeButton("Nanti", null)
                .show()
        } else {
            ActivityCompat.requestPermissions(
                this,
                arrayOf(
                    Manifest.permission.READ_EXTERNAL_STORAGE,
                    Manifest.permission.WRITE_EXTERNAL_STORAGE
                ),
                REQ_LEGACY_STORAGE
            )
        }
    }

    inner class KirimYakAndroidBridge {
        @JavascriptInterface
        fun hasStoragePermission(): Boolean = hasAllFilesAccess()

        @JavascriptInterface
        fun requestStoragePermission() {
            runOnUiThread {
                promptStoragePermission(showRationaleDialog = false)
            }
        }
    }
}
"""
    MAIN_ACTIVITY_FILE.write_text(kotlin_source, encoding="utf-8")
    print(f"Updated {MAIN_ACTIVITY_FILE}")


def configure_android_icon_background() -> None:
    bg_file = ANDROID_DIR / "app" / "src" / "main" / "res" / "values" / "ic_launcher_background.xml"
    bg_file.parent.mkdir(parents=True, exist_ok=True)
    xml = """<?xml version="1.0" encoding="utf-8"?>
<resources>
    <color name="ic_launcher_background">#0F766E</color>
</resources>
"""
    bg_file.write_text(xml, encoding="utf-8")
    print(f"Updated {bg_file}")


def main() -> None:
    configure_gradle()
    configure_proguard()
    configure_manifest()
    configure_main_activity()
    configure_android_icon_background()


if __name__ == "__main__":
    main()
