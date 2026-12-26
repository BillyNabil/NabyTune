(() => {
  if (location.origin !== "https://music.youtube.com" || window !== top) return;
  const get = key => window.ytcfg?.get(key);
  if (!get("LOGGED_IN") || !document.body) return;
  const [hint, confirm] = LABELS;
  const session = () => {
    const [channel, owner] = String(get("DATASYNC_ID") || "").split("||");
    const id = channel || owner;
    const page = String(get("DELEGATED_SESSION_ID") || (owner ? channel : ""));
    const index = String(get("SESSION_INDEX") ?? "");
    if (id && /^\d+$/.test(index)) return {id, index, page};
  };
  const current = () => {
    const header = [...document.querySelectorAll(
      "ytd-active-account-header-renderer, ytmusic-active-account-header-renderer, ytmusic-account-header-renderer, #account-header-renderer, ytmusic-multi-page-menu-renderer #header"
    )].find(el => el.getClientRects().length && el.innerText.includes("@"));
    const handle = header?.innerText.split("\n").map(s => s.trim()).find(s => s.startsWith("@"));
    const scope = session();
    if (handle && scope) return {handle, ...scope};
  };
  const profile = current();
  if (window.__nabySelection) {
    const selected = window.__nabySelection;
    const scope = session();
    if (scope && selected.index === scope.index && selected.page === scope.page &&
        selected.id === scope.id) return selected;
    delete window.__nabySelection;
  }
  let button = document.getElementById("naby-confirm");
  if (!button) {
    button = document.createElement("button");
    button.id = "naby-confirm";
    button.style.cssText = "position:fixed;bottom:12px;left:5%;width:90%;padding:12px;background:white;color:black;border-radius:22px;z-index:2147483647;font:600 14px system-ui;cursor:pointer";
    document.body.append(button);
  }
  button.textContent = profile ? confirm + " " + profile.handle : hint;
  // Keep the account menu open until the trusted click arrives.
  button.onmousedown = button.onpointerdown = event => {
    if (profile && event.isTrusted && event.button === 0) {
      event.preventDefault();
      event.stopPropagation();
    }
  };
  button.onclick = event => {
    if (!event.isTrusted) return;
    if (!profile) {
      document.querySelector("ytmusic-nav-bar ytmusic-settings-button #avatar-btn, ytmusic-nav-bar ytmusic-settings-button button, ytmusic-nav-bar #avatar-btn")?.click();
    } else if (JSON.stringify(current()) === JSON.stringify(profile)) {
      event.stopPropagation();
      window.__nabySelection = profile;
    }
  };
})()
