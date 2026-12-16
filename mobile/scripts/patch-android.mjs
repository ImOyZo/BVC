// Runs after `cap add android` and `cap sync android`. Adds our own parts to the generated project:
// the code in native/, what it needs in the manifest, the version in package.json, and where to look
// for updates (BVC_UPDATE_URL, set by the release workflow; without it the app doesn't update).
import { cpSync, readFileSync, writeFileSync } from "node:fs";

function edit(path, change) {
  writeFileSync(path, change(readFileSync(path, "utf8")));
}

/** Add the lines that aren't there yet, before `end`. */
function insert(xml, end, lines) {
  const missing = lines.filter((line) => !xml.includes(line));
  return xml.replace(end, missing.map((line) => `    ${line}\n`).join("") + end);
}

cpSync("native", "android/app/src/main/java/id/bvc/mobile", { recursive: true });

const permissions = [
  "CAMERA", "RECORD_AUDIO", "MODIFY_AUDIO_SETTINGS", "BLUETOOTH_CONNECT",
  // For CallService, which keeps a call going while the phone is locked.
  "FOREGROUND_SERVICE", "FOREGROUND_SERVICE_MICROPHONE", "FOREGROUND_SERVICE_MEDIA_PLAYBACK",
  "POST_NOTIFICATIONS", "WAKE_LOCK",
  // For Updater.
  "REQUEST_INSTALL_PACKAGES", "UPDATE_PACKAGES_WITHOUT_USER_ACTION",
];
edit("android/app/src/main/AndroidManifest.xml", (xml) => {
  xml = insert(xml, "</application>", [
    '<service android:name=".CallService" android:exported="false" android:stopWithTask="true" android:foregroundServiceType="microphone|mediaPlayback" />',
    '<receiver android:name=".Updater" android:exported="false" />',
  ]);
  return insert(xml, "</manifest>", [
    ...permissions.map((name) => `<uses-permission android:name="android.permission.${name}" />`),
    '<uses-feature android:name="android.hardware.camera" android:required="false" />',
    '<uses-feature android:name="android.hardware.microphone" android:required="false" />',
  ]);
});

writeFileSync("android/app/src/main/res/values/update.xml",
  `<resources>\n    <string name="update_url" translatable="false">${process.env.BVC_UPDATE_URL ?? ""}</string>\n</resources>\n`);

const { version } = JSON.parse(readFileSync("package.json", "utf8"));
const [major, minor, patch] = version.split(".").map(Number);
// Android only installs an update when this number is higher than the installed one.
const versionCode = major * 10000 + minor * 100 + patch;
if (!(versionCode > 0)) throw new Error(`The version must look like 1.2.3, not ${version}`);
edit("android/app/build.gradle", (gradle) => gradle
  .replace(/versionCode \d+/, `versionCode ${versionCode}`)
  .replace(/versionName ".*"/, `versionName "${version}"`));
