import type { CapacitorConfig } from "@capacitor/cli";

// The app opens your BVC server, so the page, login cookie and WebSocket share one origin, like
// in a browser tab. The address is fixed when the app is built.
const url = process.env.BVC_SERVER_URL?.trim().replace(/\/+$/, "");

if (!url?.startsWith("https://")) {
  throw new Error("Set BVC_SERVER_URL to the https:// address of your server (Android blocks the camera on http).");
}

const config: CapacitorConfig = {
  appId: "id.bvc.mobile",
  appName: "BVC",
  webDir: "www",
  server: {
    url,
    allowNavigation: [new URL(url).host],
    errorPath: `index.html?server=${encodeURIComponent(url)}`,
  },
};

export default config;
