// Runs after `cap add android` and `cap sync android`. Puts what Capacitor doesn't know about in
// the generated project: the camera and microphone permissions, and the version in package.json.
import { readFileSync, writeFileSync } from "node:fs";

function edit(path, change) {
  writeFileSync(path, change(readFileSync(path, "utf8")));
}

const entries = [
  '<uses-permission android:name="android.permission.CAMERA" />',
  '<uses-permission android:name="android.permission.RECORD_AUDIO" />',
  '<uses-permission android:name="android.permission.MODIFY_AUDIO_SETTINGS" />',
  '<uses-permission android:name="android.permission.BLUETOOTH_CONNECT" />',
  '<uses-feature android:name="android.hardware.camera" android:required="false" />',
  '<uses-feature android:name="android.hardware.microphone" android:required="false" />',
];
edit("android/app/src/main/AndroidManifest.xml", (xml) => {
  const missing = entries.filter((entry) => !xml.includes(entry));
  return xml.replace("</manifest>", missing.map((entry) => `    ${entry}\n`).join("") + "</manifest>");
});

const { version } = JSON.parse(readFileSync("package.json", "utf8"));
const [major, minor, patch] = version.split(".").map(Number);
// Android only installs an update when this number is higher than the installed one.
const versionCode = major * 10000 + minor * 100 + patch;
if (!(versionCode > 0)) throw new Error(`The version must look like 1.2.3, not ${version}`);
edit("android/app/build.gradle", (gradle) => gradle
  .replace(/versionCode \d+/, `versionCode ${versionCode}`)
  .replace(/versionName ".*"/, `versionName "${version}"`));
