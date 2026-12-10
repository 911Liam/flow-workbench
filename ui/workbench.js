"use strict";
const el = (id) => document.getElementById(id);
const send = (action, fields = {}) =>
  window.ipc.postMessage(JSON.stringify({ action, ...fields }));
const FREQUENT_LIMIT = 7;
const categories = [
  "全部分类",
  "办公",
  "开发",
  "设计",
  "通讯",
  "娱乐",
  "系统工具",
  "未分类",
];
const state = {
  apps: [],
  prefs: { favorites: [], hidden: [], launches: {}, categories: {} },
  scope: "all",
  category: categories[0],
  selected: null,
  context: null,
  query: "",
  matches: new Map(),
  collapsed: { user: false, system: false },
};
const fav = (id) => state.prefs.favorites.includes(id),
  hidden = (id) => state.prefs.hidden.includes(id);
const category = (a) =>
    state.prefs.categories[a.id] ?? a.suggestedCategory ?? "未分类",
  uses = (a) => state.prefs.launches[a.id] || 0;
const source = (a) => (a.system ? "Windows 自带" : "已安装应用");
const make = (tag, cls, text) => {
  const n = document.createElement(tag);
  if (cls) n.className = cls;
  if (text !== undefined) n.textContent = text;
  return n;
};
const scopeApps = () =>
  state.apps.filter(
    (a) =>
      !hidden(a.id) &&
      (state.scope !== "frequent" || uses(a) > 0) &&
      (state.scope !== "favorite" || fav(a.id)),
  );
function visible() {
  const apps = scopeApps().filter(
    (a) =>
      (state.category === categories[0] || category(a) === state.category) &&
      (!state.query || state.matches.has(a.id)),
  );
  if (state.query)
    apps.sort(
      (a, b) => state.matches.get(b.id).score - state.matches.get(a.id).score,
    );
  else if (state.scope === "frequent") apps.sort((a, b) => uses(b) - uses(a));
  return apps;
}
function toast(message, undo) {
  const box = make("div", "toast", message);
  if (undo) {
    const b = make("button", "", "撤销");
    b.onclick = () => {
      undo();
      box.remove();
    };
    box.append(b);
  }
  el("toastContainer").append(box);
  setTimeout(() => box.remove(), 3500);
}
function icon(app) {
  if (app.icon) {
    const i = make("img", "icon");
    i.alt = "";
    i.src = app.icon;
    return i;
  }
  const placeholder = make("span", "icon fallback", Array.from(app.name)[0] || "◇");
  placeholder.dataset.id = app.id;
  return placeholder;
}
function updateIcons(batch) {
  const updated = new Map();
  for (const [index, image] of batch) {
    const app = state.apps[index];
    if (app) {
      app.icon = image;
      updated.set(app.id, app);
    }
  }
  document.querySelectorAll(".icon.fallback").forEach((node) => {
    const app = updated.get(node.dataset.id);
    if (app) node.replaceWith(icon(app));
  });
}
function nameLabel(app) {
  const label = make("span", "name");
  const hits = new Set(state.matches.get(app.id)?.hits || []);
  let run = null,
    marked = null;
  Array.from(app.name).forEach((ch, i) => {
    const next = hits.has(i);
    if (next !== marked) {
      run = make(next ? "mark" : "span");
      label.append(run);
      marked = next;
    }
    run.append(ch);
  });
  return label;
}
function select(id) {
  const previous = state.selected;
  state.selected = id;
  for (const changed of new Set([previous, id])) {
    if (!changed) continue;
    const on = changed === id;
    document.querySelectorAll(`.card[data-id="${CSS.escape(changed)}"]`).forEach((c) => {
      c.classList.toggle("selected", on);
      c.setAttribute("aria-pressed", String(on));
    });
  }
  const footer = el("footerFavoriteBtn");
  footer.disabled = !id;
  footer.textContent = id
    ? fav(id)
      ? "取消收藏"
      : "加入收藏"
    : "选择应用以收藏";
}
function place(node, x, y) {
  const bounds = node.getBoundingClientRect();
  node.style.left = `${Math.max(4, Math.min(x, innerWidth - bounds.width - 6))}px`;
  node.style.top = `${Math.max(4, Math.min(y, innerHeight - bounds.height - 6))}px`;
}
function menu(app, x, y) {
  select(app.id);
  state.context = app.id;
  el("contextAppName").textContent = app.name;
  el("contextAppMeta").textContent = source(app) + " · " + category(app);
  el("contextAppPath").textContent = app.path || "";
  el("ctxFavoriteLabel").textContent = fav(app.id) ? "取消收藏" : "加入收藏";
  const manual = Object.hasOwn(state.prefs.categories, app.id);
  const choices = ["auto", ...categories.slice(1)].map((value) => {
    const automatic = value === "auto";
    const selected = automatic ? !manual : manual && category(app) === value;
    const button = make(
      "button",
      automatic ? "auto-choice" : "",
      automatic ? `自动 · ${app.suggestedCategory || "未分类"}` : value,
    );
    button.type = "button";
    button.setAttribute("aria-pressed", String(selected));
    button.onclick = () => {
      send("category", { id: app.id, category: value });
      closeMenu();
    };
    return button;
  });
  el("categoryChoices").replaceChildren(...choices);
  el("ctxOpenLocationBtn").disabled = !app.canLocate;
  el("ctxOpenLocationBtn").title = app.canLocate
    ? "打开应用安装位置"
    : "Windows 未提供可打开的安装位置";
  el("contextMenu").hidden = false;
  place(el("contextMenu"), x, y);
}
function card(app, compact) {
  const c = make("button", compact ? "card compact" : "card");
  c.dataset.id = app.id;
  c.setAttribute("aria-label", app.name);
  c.setAttribute("aria-pressed", "false");
  c.append(icon(app));
  const label = nameLabel(app);
  if (compact) {
    const d = make("div");
    d.append(label, make("small", "", category(app)));
    c.append(d);
  } else {
    c.append(label);
    if (fav(app.id)) c.append(make("span", "favoriteMark", "★"));
  }
  c.onfocus = () => select(app.id);
  c.onclick = (event) => {
    if (event.detail > 1) return;
    select(app.id);
    send("launch", { id: app.id });
  };
  c.oncontextmenu = (e) => {
    e.preventDefault();
    menu(app, e.clientX, e.clientY);
  };
  return c;
}
function paintTabs() {
  const base = scopeApps();
  document
    .querySelectorAll("[data-scope]")
    .forEach((b) =>
      b.setAttribute("aria-pressed", String(b.dataset.scope === state.scope)),
    );
  el("categoryTabs").replaceChildren(
    ...categories.map((cat, i) => {
      const b = make("button", "", cat);
      b.setAttribute("aria-pressed", String(state.category === cat));
      b.append(
        make(
          "small",
          "",
          i ? base.filter((a) => category(a) === cat).length : base.length,
        ),
      );
      b.onclick = () => {
        state.category = cat;
        render();
      };
      return b;
    }),
  );
}
function renderBrowse(found) {
  const top = scopeApps()
    .filter((a) => uses(a) > 0)
    .sort((a, b) => uses(b) - uses(a))
    .slice(0, FREQUENT_LIMIT);
  el("frequentBarSection").hidden = !(
    state.scope === "all" &&
    state.category === categories[0] &&
    top.length
  );
  el("frequentBarCount").textContent = `${top.length} / ${FREQUENT_LIMIT}`;
  el("frequentBarGrid").replaceChildren(...top.map((a) => card(a, true)));
  for (const [kind, prefix, title, jump] of [
    ["user", "userInstalled", "已安装应用", "jumpUserBtn"],
    ["system", "systemInstalled", "Windows 自带", "jumpSystemBtn"],
  ]) {
    const items = found.filter((a) => a.system === (kind === "system"));
    el(prefix + "Section").hidden = !items.length;
    const button = el(prefix + "Section").querySelector("button");
    button.setAttribute("aria-expanded", String(!state.collapsed[kind]));
    el(kind + "GroupTitle").textContent = `${title} (${items.length})`;
    const grid = el(prefix + "Grid");
    grid.hidden = state.collapsed[kind];
    grid.replaceChildren(
      ...(grid.hidden ? [] : items.map((a) => card(a, false))),
    );
    el(jump).disabled = !items.length;
  }
}
let resultCount = 0;
let request = 0;
let waitingForResults = false;
let pendingLaunch = false;
function paintStatus() {
  const scanning = el("refreshAppsBtn").disabled && !state.apps.length;
  el("emptyState").hidden = !!resultCount || scanning || waitingForResults;
  el("statusSummary").textContent = scanning
    ? "正在读取应用…"
    : waitingForResults
      ? "正在搜索…"
      : `${resultCount} 个应用`;
}
function paintFiltered() {
  const filtered = state.apps.filter((a) => hidden(a.id));
  el("filteredCountBadge").textContent = filtered.length;
  el("drawerCountBadge").textContent = filtered.length;
  el("clearAllFilteredBtn").disabled = !filtered.length;
  if (el("filterDrawer").hidden) return;
  el("filteredListContainer").replaceChildren(
    ...(filtered.length
      ? filtered.map((a) => {
          const row = make("div", "restoreRow"),
            info = make("div"),
            b = make("button", "restore", "移出过滤");
          info.append(
            make("strong", "", a.name),
            make("small", "", source(a) + " · " + category(a)),
          );
          b.onclick = () => send("restore", { id: a.id });
          row.append(icon(a), info, b);
          return row;
        })
      : [make("small", "", "当前没有被过滤的应用")]),
  );
}
function paintResults() {
  const found = waitingForResults ? [] : visible();
  const searching = !!state.query;
  el("groupedListsContainer").hidden = searching;
  el("sourceJumps").hidden = searching;
  const grid = el("searchGrid");
  grid.hidden = !searching;
  if (searching) {
    el("frequentBarSection").hidden = true;
    grid.replaceChildren(...found.map((app) => card(app, false)));
    select(found[0]?.id ?? null);
  } else {
    grid.replaceChildren();
    renderBrowse(found);
    select(found.some((app) => app.id === state.selected) ? state.selected : null);
  }
  resultCount = found.length;
  paintStatus();
}
function render() {
  paintTabs();
  paintResults();
}
function requestResults() {
  request++;
  waitingForResults = !!state.query;
  state.matches.clear();
  if (waitingForResults) send("search", { query: state.query, request });
  paintResults();
}
function search() {
  pendingLaunch = false;
  state.query = el("searchInput").value.trim();
  el("clearSearchBtn").hidden = !el("searchInput").value;
  requestResults();
}
function clearSearch() {
  const field = el("searchInput");
  field.value = "";
  search();
  field.focus();
}
function reset() {
  state.scope = "all";
  state.category = categories[0];
  el("searchInput").value = "";
  state.selected = null;
  paintTabs();
  search();
  el("searchInput").focus();
}
function closeMenu() {
  el("contextMenu").hidden = true;
  state.context = null;
}
function drawer(open, returnFocus = true) {
  closeMenu();
  el("filterDrawer").hidden = !open;
  el("workbenchWindow")
    .querySelectorAll(":scope > :not(aside)")
    .forEach((n) => (n.inert = open));
  if (open) {
    paintFiltered();
    el("closeFilterDrawerBtn").focus();
  } else if (returnFocus) el("openFilterDrawerBtn").focus();
}
window.workbenchEvent = (type, data) => {
  switch (type) {
    case "catalog":
      state.apps = data;
      closeMenu();
      paintFiltered();
      paintTabs();
      requestResults();
      break;
    case "preferences":
      state.prefs = data;
      paintFiltered();
      paintTabs();
      requestResults();
      break;
    case "icons":
      updateIcons(data);
      break;
    case "results":
      if (!waitingForResults || data.request !== request) return;
      waitingForResults = false;
      state.matches = new Map(data.items.map((item) => [item.id, item]));
      paintResults();
      if (pendingLaunch) {
        pendingLaunch = false;
        launchFirst();
      }
      break;
    case "busy":
      el("refreshAppsBtn").disabled = data;
      el("refreshAppsBtn").classList.toggle("busy", data);
      paintStatus();
      break;
    case "notice":
      toast(
        data.message,
        data.undo ? () => send("restore", { id: data.undo }) : null,
      );
      break;
    case "focus":
      drawer(false, false);
      const field = el("searchInput");
      field.focus({ preventScroll: true });
      field.select();
      break;
  }
};
el("logoResetBtn").onclick = reset;
el("resetFiltersBtn").onclick = reset;
el("searchInput").oninput = search;
el("searchInput").onfocus = () => {
  if (state.query) select(firstCard()?.dataset.id ?? null);
};
el("searchInput").onblur = () => { pendingLaunch = false; };
el("clearSearchBtn").onclick = clearSearch;
el("refreshAppsBtn").onclick = () => send("refresh");
for (const b of document.querySelectorAll("[data-scope]"))
  b.onclick = () => {
    state.scope = b.dataset.scope;
    render();
  };
el("viewAllFrequentBtn").onclick = () => {
  state.scope = "frequent";
  render();
};
for (const [kind, toggle, jump] of [
  ["user", "toggleUserGroupBtn", "jumpUserBtn"],
  ["system", "toggleSystemGroupBtn", "jumpSystemBtn"],
]) {
  el(toggle).onclick = () => {
    state.collapsed[kind] = !state.collapsed[kind];
    render();
  };
  el(jump).onclick = () => {
    state.collapsed[kind] = false;
    render();
    el(toggle).scrollIntoView({ behavior: "smooth", block: "start" });
  };
}
for (const [button, action] of [
  ["ctxLaunchBtn", "launch"],
  ["ctxOpenLocationBtn", "locate"],
  ["ctxToggleFavoriteBtn", "favorite"],
  ["ctxAddFilterBtn", "hideApp"],
])
  el(button).onclick = () => {
    if (state.context) send(action, { id: state.context });
    closeMenu();
  };
el("footerFavoriteBtn").onclick = () => {
  if (state.selected) send("favorite", { id: state.selected });
};
for (const button of ["emptyOpenFilterBtn", "openFilterDrawerBtn"])
  el(button).onclick = () => drawer(true);
el("closeFilterDrawerBtn").onclick = () => drawer(false);
el("clearAllFilteredBtn").onclick = () => send("restoreAll");
document.addEventListener("click", (e) => {
  if (!el("contextMenu").contains(e.target)) closeMenu();
});
el("gridScrollArea").onscroll = () => {
  closeMenu();
};
document.addEventListener("contextmenu", (e) => e.preventDefault());
function launchFirst() {
  const first = firstCard();
  if (first) send("launch", { id: first.dataset.id });
}
function firstCard() {
  if (state.query) return el("searchGrid").firstElementChild;
  return [...document.querySelectorAll(".card")].find((card) => !card.closest("[hidden]"));
}
function adjacentCard(buttons, current, key) {
  const direction = key === "ArrowLeft" || key === "ArrowUp" ? -1 : 1;
  const neighbor = buttons[buttons.indexOf(current) + direction] ?? current;
  if (key === "ArrowLeft" || key === "ArrowRight") return neighbor;

  const origin = current.getBoundingClientRect();
  let next = neighbor;
  let closestRow = Infinity;
  let closestColumn = Infinity;
  for (const button of buttons) {
    const rect = button.getBoundingClientRect();
    const row = (rect.top - origin.top) * direction;
    const column = Math.abs(rect.left - origin.left);
    // Hover can lift one card by a pixel within the same layout row.
    if (row <= 2) continue;
    if (row < closestRow - 2 || (Math.abs(row - closestRow) <= 2 && column < closestColumn)) {
      next = button;
      closestRow = row;
      closestColumn = column;
    }
  }
  return next;
}
document.addEventListener("keydown", (e) => {
  const field = el("searchInput");
  const editing = e.target.closest(
    "input,textarea,select,[contenteditable=true]",
  );
  if (
    e.isComposing ||
    e.keyCode === 229 ||
    e.key === "Process" ||
    e.key === "Dead"
  ) {
    if (!editing && el("filterDrawer").hidden && el("contextMenu").hidden)
      field.focus();
    return;
  }
  if (e.ctrlKey && !e.shiftKey && !e.altKey && !e.metaKey && (e.code === "KeyI" || e.key.toLowerCase() === "i")) {
    e.preventDefault();
    pendingLaunch = false;
    if (!e.repeat) send("openSettings");
    return;
  }
  if (e.key === "Escape") {
    e.preventDefault();
    if (e.repeat) return;
    pendingLaunch = false;
    if (field.value) {
      drawer(false, false);
      clearSearch();
    } else if (!el("contextMenu").hidden) closeMenu();
    else if (!el("filterDrawer").hidden) drawer(false);
    else send("hide");
    return;
  }
  if (!el("filterDrawer").hidden || !el("contextMenu").hidden) return;
  const input = e.target === el("searchInput"),
    active = e.target.closest(".card");
  if (
    !editing &&
    e.key.length === 1 &&
    !e.ctrlKey &&
    !e.altKey &&
    !e.metaKey &&
    !(e.key === " " && e.target.closest("button"))
  ) {
    e.preventDefault();
    field.focus({ preventScroll: true });
    field.setRangeText(
      e.key,
      field.selectionStart ?? field.value.length,
      field.selectionEnd ?? field.value.length,
      "end",
    );
    search();
    return;
  }
  if (!input && !active) return;
  if (e.key === "Enter" && e.repeat) {
    e.preventDefault();
    return;
  }
  if (e.key === "Enter" && !e.repeat) {
    if (active) send("launch", { id: active.dataset.id });
    else if (waitingForResults) pendingLaunch = true;
    else launchFirst();
    e.preventDefault();
    return;
  }
  if (!["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"].includes(e.key)) return;
  if (input && e.key !== "ArrowDown" && !(state.query && e.key === "ArrowUp")) return;
  const buttons = [...document.querySelectorAll(".card")].filter((b) => !b.closest("[hidden]"));
  if (!buttons.length) return;
  const next = input && !state.query ? buttons[0] : adjacentCard(buttons, active ?? buttons[0], e.key);
  next.focus();
  e.preventDefault();
});
// Win32 supplies native resizing for the borderless surface.
document.addEventListener(
  "mousedown",
  (event) => {
    if (event.button !== 0) return;
    const grip = 4;
    const left = event.clientX < grip,
      right = event.clientX >= innerWidth - grip;
    const top = event.clientY < grip,
      bottom = event.clientY >= innerHeight - grip;
    const edge = top
      ? left
        ? 4
        : right
          ? 5
          : 3
      : bottom
        ? left
          ? 7
          : right
            ? 8
            : 6
        : left
          ? 1
          : right
            ? 2
            : 0;
    if (edge) {
      event.preventDefault();
      event.stopPropagation();
      send("resize", { edge });
    }
  },
  true,
);
const toolbar = el("workbenchWindow").firstElementChild;
toolbar.addEventListener("mousedown", (e) => {
  if (e.button === 0 && !e.target.closest("button,input,select")) {
    e.preventDefault();
    send("drag");
  }
});
render();
send("ready");
