// Small helpers shared by the pages: backend requests, toasts, dialogs.

// Empty means the server this page came from. Set it before loading to use another one.
export const API_BASE = window.CALLAPP_API_BASE ?? "";

export const $ = (id) => document.getElementById(id);

/** Call the backend. Errors have a readable `message`, and `status` if the server answered. */
export async function api(method, path, body, timeout = 15000) {
  let res;
  try {
    res = await fetch(`${API_BASE}/api${path}`, {
      method,
      headers: body ? { "Content-Type": "application/json" } : {},
      body: body ? JSON.stringify(body) : undefined,
      signal: AbortSignal.timeout(timeout), // a dropped network can leave requests hanging
    });
  } catch (e) {
    throw new Error("Could not reach the server. Check your connection", { cause: e });
  }
  const data = await res.json().catch(() => ({}));
  if (!res.ok) {
    const err = new Error(data.errorDescription || `Server error ${res.status}`);
    err.status = res.status;
    throw err;
  }
  return data;
}

export function toast(text, isError = false) {
  const el = document.createElement("div");
  el.className = "toast" + (isError ? " err" : "");
  el.textContent = text;
  $("toasts").append(el);
  setTimeout(() => el.remove(), 3600);
}

/** Create an element: h("button", { className: "ghost", onclick }, "Text", child, ...) */
export function h(tag, props = {}, ...children) {
  const el = Object.assign(document.createElement(tag), props);
  el.append(...children.filter((c) => c != null && c !== false));
  return el;
}

/** The same name always gets the same colour. */
export function colorFor(name) {
  let hue = 0;
  for (const c of name) hue = (hue * 31 + c.charCodeAt(0)) % 360;
  return `hsl(${hue} 55% 45%)`;
}

export const initial = (name) => (name.trim()[0] || "?").toUpperCase();

/** Small round picture: the first letter of a name on its colour. */
export const avatar = (name) =>
  h("span", { className: "mini-avatar", ariaHidden: "true", style: `background: ${colorFor(name)}` }, initial(name));

/**
 * Ask for confirmation, or for a text when `input` is given.
 * Resolves to the text (or true), or null when cancelled.
 */
export function ask({ title, text = "", ok = "OK", danger = false, input }) {
  return new Promise((resolve) => {
    const field = input && h("input", { required: true, ...input });
    const cancel = h("button", { type: "button", className: "ghost", onclick: () => dialog.close() }, "Cancel");
    const form = h("form", { method: "dialog", className: "join-form" },
      h("h2", {}, title),
      text && h("p", { className: "muted" }, text),
      field,
      h("div", { className: "row end" }, cancel, h("button", { className: danger ? "primary danger" : "primary" }, ok)));
    let answer = null;
    form.onsubmit = () => { answer = field ? field.value.trim() : true; };
    const dialog = h("dialog", {}, form);
    dialog.onclose = () => {
      dialog.remove();
      resolve(answer || null);
    };
    document.body.append(dialog);
    dialog.showModal();
    if (danger) cancel.focus();
  });
}
