"use strict";

const zone = Intl.DateTimeFormat().resolvedOptions().timeZone;
const dated = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });
const relative = new Intl.RelativeTimeFormat(undefined, { numeric: "auto" });
const units = [
  ["year", 31536000],
  ["month", 2592000],
  ["day", 86400],
  ["hour", 3600],
  ["minute", 60],
  ["second", 1],
];

function ago(at) {
  const seconds = (at - Date.now()) / 1000;
  const [unit, size] = units.find(([, size]) => Math.abs(seconds) >= size) || units[5];
  return relative.format(Math.round(seconds / size), unit);
}

// server times arrive in UTC; show each in the viewer's own zone
function localize(root) {
  for (const time of root.querySelectorAll("time[data-at]")) {
    const at = new Date(Number(time.dataset.at));
    time.title = `${dated.format(at)} (${zone})`;
    time.textContent = time.classList.contains("ago") ? ago(at) : dated.format(at);
  }
}

// a block opens into its two halves, fetched the first time it opens
document.addEventListener(
  "toggle",
  async (event) => {
    const details = event.target;
    if (!(details instanceof HTMLDetailsElement) || !details.open || details.dataset.opened) {
      return;
    }
    details.dataset.opened = "yes";
    const lines = details.querySelector(":scope > .kids > .lines");
    const response = await fetch(details.dataset.halves, { credentials: "same-origin" });
    if (!response.ok) {
      location.reload();
      return;
    }
    lines.innerHTML = await response.text();
    localize(lines);
  },
  true,
);

const signIn = document.getElementById("sign-in");
if (signIn) {
  signIn.addEventListener("submit", async (event) => {
    event.preventDefault();
    const error = signIn.querySelector(".error");
    const button = signIn.querySelector("button");
    button.disabled = true;
    const response = await fetch("/auth/login", {
      method: "POST",
      credentials: "same-origin",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ password: signIn.password.value }),
    });
    button.disabled = false;
    if (response.ok) {
      if (location.pathname === "/dashboard/sign-in") {
        location.assign("/dashboard");
      } else {
        location.reload();
      }
      return;
    }
    error.textContent = await response.text();
    error.hidden = false;
    signIn.password.select();
  });
}

for (const button of document.querySelectorAll("[data-sign-out]")) {
  button.addEventListener("click", async () => {
    await fetch("/auth/logout", { method: "POST", credentials: "same-origin" });
    location.assign("/dashboard");
  });
}

localize(document);
