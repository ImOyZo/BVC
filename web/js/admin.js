// Admin panel: approve accounts, manage them, create rooms and choose who can join them.
// The server checks admin rights on every request; hiding the panel is only for looks.

import { $, api, ask, avatar, h, toast } from "./api.js";

let data = { users: [], rooms: [] };
let myId = null;

export async function openAdmin(me) {
  myId = me.id;
  await refresh();
}

async function refresh() {
  data = await api("GET", "/admin/overview");
  render();
}

/** Send a change, then show the new state. Errors are shown as a toast. */
async function change(method, path, body) {
  try {
    await api(method, path, body);
    return true;
  } catch (e) {
    toast(e.message, true);
    return false;
  } finally {
    await refresh().catch((e) => toast(e.message, true));
  }
}

const button = (text, onclick, className = "ghost") => h("button", { type: "button", className, onclick }, text);
const date = (ms) => (ms ? new Date(ms).toLocaleDateString([], { dateStyle: "medium" }) : "never");
/** Name and email, for lists where two people may share a name. */
const label = (u) => `${u.displayName} (${u.email ?? u.username ?? "no email"})`;

function render() {
  const waiting = data.users.filter((u) => !u.approved);
  const accounts = data.users.filter((u) => u.approved);
  $("admin-waiting").replaceChildren(
    ...(waiting.length ? waiting.map(waitingRow) : [h("p", { className: "muted" }, "Nobody is waiting.")]));
  $("admin-rooms").replaceChildren(
    ...(data.rooms.length ? data.rooms.map(roomBox) : [h("p", { className: "muted" }, "No rooms yet. Add the first one above.")]));
  $("admin-users").replaceChildren(...accounts.map(accountRow));
  $("count-waiting").textContent = waiting.length;
  $("count-rooms").textContent = data.rooms.length;
  $("count-users").textContent = accounts.length;
}

function person(u, details) {
  return h("div", { className: "person" },
    avatar(u.displayName),
    h("div", {},
      h("div", {}, h("strong", {}, u.displayName),
        u.isAdmin && h("span", { className: "tag" }, "Admin"),
        u.disabled && h("span", { className: "tag off" }, "Disabled"),
        u.id === myId && h("span", { className: "muted" }, " (you)")),
      h("div", { className: "muted" }, u.email ?? `No email yet (old username: ${u.username})`),
      h("div", { className: "muted small" }, details)));
}

function waitingRow(u) {
  return h("div", { className: "admin-row" },
    person(u, `Registered ${date(u.createdAt)}`),
    h("div", { className: "row" },
      button("Approve", () => change("PATCH", `/admin/users/${u.id}`, { approve: true }), "primary compact"),
      button("Reject", async () => {
        const yes = await ask({
          title: `Reject ${u.displayName}?`,
          text: "This deletes the account. They can register again.",
          ok: "Reject", danger: true,
        });
        if (yes) change("DELETE", `/admin/users/${u.id}`);
      })));
}

function accountRow(u) {
  const path = `/admin/users/${u.id}`;
  const mine = u.id === myId;
  return h("div", { className: "admin-row" },
    person(u, `Last login: ${date(u.lastLoginAt)}`),
    h("div", { className: "row" },
      button(u.email ? "Change email" : "Set email", async () => {
        const email = await ask({
          title: `Email for ${u.displayName}`,
          text: "They log in with this address, and password reset links go to it.",
          ok: "Save",
          input: { type: "email", maxLength: 254, value: u.email ?? "" },
        });
        if (email) change("PATCH", path, { email });
      }),
      !mine && button(u.isAdmin ? "Remove admin" : "Make admin", async () => {
        const yes = u.isAdmin || await ask({
          title: `Make ${u.displayName} an admin?`,
          text: "Admins can manage all accounts and rooms, and can join every room.",
          ok: "Make admin",
        });
        if (yes) change("PATCH", path, { isAdmin: !u.isAdmin });
      }),
      !mine && button(u.disabled ? "Enable" : "Disable", () => change("PATCH", path, { disabled: !u.disabled })),
      !mine && button("Delete", async () => {
        const yes = await ask({
          title: `Delete ${u.displayName}?`,
          text: "This can't be undone. To only block them, use Disable.",
          ok: "Delete", danger: true,
        });
        if (yes) change("DELETE", path);
      })));
}

function roomBox(room) {
  const path = `/admin/rooms/${room.id}`;
  const members = data.users.filter((u) => room.memberIds.includes(u.id));
  // Admins can join every room already.
  const others = data.users.filter((u) => u.approved && !u.isAdmin && !room.memberIds.includes(u.id));

  const add = h("select", {
    ariaLabel: `Add someone to ${room.name}`,
    disabled: !others.length,
    onchange: () => change("PUT", `${path}/members/${add.value}`),
  }, h("option", { value: "" }, others.length ? "Add someone…" : "Everyone is added"),
    ...others.map((u) => h("option", { value: u.id }, label(u))));

  return h("div", { className: "admin-room" },
    h("div", { className: "row between" },
      h("strong", {}, room.name),
      h("div", { className: "row" },
        button("Rename", async () => {
          const name = await ask({
            title: "Rename room", ok: "Save", input: { maxLength: 64, value: room.name },
          });
          if (name) change("PATCH", path, { name });
        }),
        button("Delete", async () => {
          const yes = await ask({
            title: `Delete ${room.name}?`,
            text: "Anyone in the room is disconnected. This can't be undone.",
            ok: "Delete", danger: true,
          });
          if (yes) change("DELETE", path);
        }))),
    h("div", { className: "chips" },
      ...members.map((u) => h("span", { className: "chip", title: label(u) }, u.displayName,
        h("button", {
          type: "button", ariaLabel: `Remove ${u.displayName} from ${room.name}`, title: "Remove from room",
          onclick: () => change("DELETE", `${path}/members/${u.id}`),
        }, "✕"))),
      !members.length && h("span", { className: "muted small" }, "Only admins can see this room.")),
    add);
}

$("room-form").onsubmit = async (e) => {
  e.preventDefault();
  const name = $("new-room").value.trim();
  if (name && await change("POST", "/admin/rooms", { name })) $("new-room").value = "";
};
$("admin-refresh").onclick = () => refresh().catch((e) => toast(e.message, true));
