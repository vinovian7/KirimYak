#!/usr/bin/env python3
"""Configure generated Tauri v2 Android project for crash-free release builds."""

from pathlib import Path
import re

ANDROID_DIR = Path("src-tauri/gen/android")
GRADLE_FILE = ANDROID_DIR / "app" / "build.gradle.kts"
PROGUARD_FILE = ANDROID_DIR / "app" / "proguard-rules.pro"
MANIFEST_FILE = ANDROID_DIR / "app" / "src" / "main" / "AndroidManifest.xml"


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
# KirimYak Tauri v2 & JNI keep rules
-keep class app.tauri.** { *; }
-keep class com.plugin.** { *; }
-keep class com.vinovian7.kirimyak.** { *; }
-keepclassmembers class * {
    @app.tauri.annotation.Command *;
}
-keepclassmembers class * {
    @app.tauri.annotation.TauriPlugin *;
}
-keepattributes *Annotation*,Signature,InnerClasses,EnclosingMethod
""".lstrip()

    existing = PROGUARD_FILE.read_text(encoding="utf-8") if PROGUARD_FILE.exists() else ""
    if "com.vinovian7.kirimyak.**" not in existing:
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


def main() -> None:
    configure_gradle()
    configure_proguard()
    configure_manifest()


if __name__ == "__main__":
    main()
