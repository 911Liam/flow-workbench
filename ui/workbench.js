"use strict";
const el = (id) => document.getElementById(id);
const send = (action, fields = {}) =>
  window.ipc.postMessage(JSON.stringify({ action, ...fields }));
const ALL_CATEGORY = "全部分类";
const DEFAULT_CATEGORIES = [
  "办公",
  "开发",
  "设计",
  "通讯",
  "娱乐",
  "系统工具",
  "未分类",
];
const CATEGORY_LABELS_EN = {
  办公: "Office",
  开发: "Development",
  设计: "Design",
  通讯: "Communication",
  娱乐: "Entertainment",
  系统工具: "Utilities",
  未分类: "Uncategorized",
};
const STRINGS = {
  zh: {
    pageTitle: "应用工作台",
    logoTitle: "应用工作台（点击重置筛选）",
    searchAria: "搜索应用",
    searchPlaceholder: "搜索应用（支持拼音全拼 / 首字母）",
    clearSearchTitle: "清空搜索",
    refreshTitle: "刷新应用列表",
    filterBtnTitle: "已过滤应用列表",
    filteredLabel: "已过滤",
    scopeAria: "视图",
    scopeAll: "全部",
    scopeFrequent: "常用",
    scopeFavorite: "收藏",
    allCategories: "全部分类",
    frequentTitle: "常用",
    viewAllFrequent: "全部常用 ›",
    searchResultsAria: "搜索结果",
    userGroup: "已安装应用",
    systemGroup: "Windows 自带",
    jumpUser: "已安装",
    jumpSystem: "Windows 自带",
    emptyText: "未找到匹配的应用",
    resetFilters: "重置筛选",
    viewFiltered: "查看已过滤",
    drawerTitle: "已过滤列表",
    restoreAll: "全部恢复",
    closeDrawerAria: "关闭已过滤列表",
    ctxLaunch: "打开应用",
    ctxOpenLocation: "打开应用安装位置",
    ctxOpenLocationTitle: "打开应用安装位置",
    ctxNoLocationTitle: "Windows 未提供可打开的安装位置",
    ctxAddFavorite: "加入收藏",
    ctxRemoveFavorite: "取消收藏",
    ctxSelectFavorite: "选择应用以收藏",
    categoryLegend: "移动到分类",
    autoCategory: (label) => `自动 · ${label}`,
    ctxAddFilter: "加到过滤（不再显示）",
    undo: "撤销",
    scanning: "正在读取应用…",
    searching: "正在搜索…",
    appCount: (n) => `${n} 个应用`,
    restoreOne: "移出过滤",
    noFiltered: "当前没有被过滤的应用",
    scrollCategoriesLeft: "向左滚动分类",
    scrollCategoriesRight: "向右滚动分类",
    historyTitle: "搜索历史",
    historyEmpty: "暂无搜索历史",
    footerHint: "右键更多操作 · Ctrl+I 设置 · Esc 收起",
  },
  en: {
    pageTitle: "App Workbench",
    logoTitle: "App Workbench (click to reset filters)",
    searchAria: "Search apps",
    searchPlaceholder: "Search apps (name, initials, or pinyin)",
    clearSearchTitle: "Clear search",
    refreshTitle: "Refresh app list",
    filterBtnTitle: "Hidden apps",
    filteredLabel: "Hidden",
    scopeAria: "View",
    scopeAll: "All",
    scopeFrequent: "Frequent",
    scopeFavorite: "Favorites",
    allCategories: "All Categories",
    frequentTitle: "Frequent",
    viewAllFrequent: "All Frequent ›",
    searchResultsAria: "Search results",
    userGroup: "Installed Apps",
    systemGroup: "Windows Built-in",
    jumpUser: "Installed",
    jumpSystem: "Windows Built-in",
    emptyText: "No matching apps found",
    resetFilters: "Reset Filters",
    viewFiltered: "View Hidden",
    drawerTitle: "Hidden Apps",
    restoreAll: "Restore All",
    closeDrawerAria: "Close hidden apps",
    ctxLaunch: "Open App",
    ctxOpenLocation: "Open Install Location",
    ctxOpenLocationTitle: "Open install location",
    ctxNoLocationTitle: "Install location is unavailable from Windows",
    ctxAddFavorite: "Add to Favorites",
    ctxRemoveFavorite: "Remove Favorite",
    ctxSelectFavorite: "Select an app to favorite",
    categoryLegend: "Move to Category",
    autoCategory: (label) => `Auto · ${label}`,
    ctxAddFilter: "Hide App (Stop Showing)",
    undo: "Undo",
    scanning: "Scanning apps…",
    searching: "Searching…",
    appCount: (n) => (n === 1 ? "1 app" : `${n} apps`),
    restoreOne: "Restore",
    noFiltered: "No hidden apps",
    scrollCategoriesLeft: "Scroll categories left",
    scrollCategoriesRight: "Scroll categories right",
    historyTitle: "Search History",
    historyEmpty: "No search history yet",
    footerHint: "Right-click for menu · Ctrl+I Settings · Esc Hide",
  },
};
const DEFAULT_HOTKEYS = {
  openHistory: { ctrl: true, shift: false, alt: false, meta: false, key: "h" },
  cycleHistoryUp: { ctrl: false, shift: false, alt: true, meta: false, key: "ArrowUp" },
  cycleHistoryDown: { ctrl: false, shift: false, alt: true, meta: false, key: "ArrowDown" },
  openContextMenu: { ctrl: true, shift: false, alt: false, meta: false, key: "o" },
  settingWindow: { ctrl: true, shift: false, alt: false, meta: false, key: "i" },
  selectPrevPage: { ctrl: false, shift: false, alt: false, meta: false, key: "PageUp" },
  selectNextPage: { ctrl: false, shift: false, alt: false, meta: false, key: "PageDown" },
  openResult: null,
};
const state = {
  apps: [],
  lang: "zh",
  theme: "auto",
  categories: [...DEFAULT_CATEGORIES],
  defaultCategory: "未分类",
  frequentLimit: 7,
  gridColumns: 7,
  prefs: { favorites: [], hidden: [], launches: {}, categories: {}, history: [] },
  hotkeys: { ...DEFAULT_HOTKEYS },
  historyIndex: -1,
  historyDraft: "",
  scope: "all",
  category: ALL_CATEGORY,
  selected: null,
  hovered: null,
  context: null,
  query: "",
  matches: new Map(),
  collapsed: { user: false, system: false },
};
const t = (key, ...args) => {
  const dict = STRINGS[state.lang] || STRINGS.zh;
  const value = dict[key];
  return typeof value === "function" ? value(...args) : value;
};
const categoryLabel = (cat) => {
  if (cat === ALL_CATEGORY) return t("allCategories");
  if (state.lang === "en") return CATEGORY_LABELS_EN[cat] || cat;
  return cat;
};
const allCategories = () => [ALL_CATEGORY, ...state.categories];
const options = () => window.workbenchOptions ?? {};
const index = {
  apps: new Map(),
  favorites: new Set(),
  hidden: new Set(),
  categories: new Set(state.categories),
};
const fav = (id) => index.favorites.has(id);
const hidden = (id) => index.hidden.has(id);
const grids = new Map();
let scoped = null;
let columns = 7;
let frequentColumns = 7;
let layoutFrame = 0;
let virtualFrame = 0;
let iconFrame = 0;
let firstCatalog = true;
const pageStarted = performance.now();
const changedIcons = new Set();
function measure(stage, start, count) {
  if (options().perf) console.debug("workbench", stage, performance.now() - start, count);
}
const category = (a) => {
    const raw =
      state.prefs.categories[a.id] ?? a.suggestedCategory ?? state.defaultCategory;
    return index.categories.has(raw) ? raw : state.defaultCategory;
  },
  uses = (a) => state.prefs.launches[a.id] || 0;
const source = (a) => (a.system ? t("systemGroup") : t("userGroup"));
const make = (tag, cls, text) => {
  const n = document.createElement(tag);
  if (cls) n.className = cls;
  if (text !== undefined) n.textContent = text;
  return n;
};
function scopeApps() {
  if (scoped?.scope !== state.scope) {
    const apps = state.apps.filter((a) => !hidden(a.id) &&
      (state.scope !== "frequent" || uses(a) > 0) &&
      (state.scope !== "favorite" || fav(a.id)));
    scoped = { scope: state.scope, apps };
  }
  return scoped.apps;
}
function visible() {
  const apps = scopeApps().filter(
    (a) =>
      (state.category === ALL_CATEGORY || category(a) === state.category) &&
      (!state.query || state.matches.has(a.id)),
  );
  if (state.query)
    apps.sort(
      (a, b) => state.matches.get(b.id).score - state.matches.get(a.id).score,
    );
  else if (state.scope === "frequent") apps.sort((a, b) => uses(b) - uses(a));
  return apps;
}
function applyTheme() {
  if (state.theme === "dark" || state.theme === "light") {
    document.documentElement.dataset.theme = state.theme;
  } else {
    delete document.documentElement.dataset.theme;
  }
}
function applyLocale() {
  document.documentElement.lang = state.lang === "en" ? "en" : "zh-CN";
  document.title = t("pageTitle");
  el("logoResetBtn").title = t("logoTitle");
  const field = el("searchInput");
  field.setAttribute("aria-label", t("searchAria"));
  field.placeholder = t("searchPlaceholder");
  el("clearSearchBtn").title = t("clearSearchTitle");
  el("refreshAppsBtn").title = t("refreshTitle");
  el("openFilterDrawerBtn").title = t("filterBtnTitle");
  el("openFilterDrawerLabel").textContent = t("filteredLabel");
  el("scopeTabs").setAttribute("aria-label", t("scopeAria"));
  el("scopeAllBtn").textContent = t("scopeAll");
  el("scopeFrequentBtn").textContent = t("scopeFrequent");
  el("scopeFavoriteBtn").textContent = t("scopeFavorite");
  el("frequentBarTitle").textContent = t("frequentTitle");
  el("viewAllFrequentBtn").textContent = t("viewAllFrequent");
  el("searchGrid").setAttribute("aria-label", t("searchResultsAria"));
  el("emptyStateText").textContent = t("emptyText");
  el("resetFiltersBtn").textContent = t("resetFilters");
  el("emptyOpenFilterBtn").textContent = t("viewFiltered");
  el("jumpUserBtn").textContent = t("jumpUser");
  el("jumpSystemBtn").textContent = t("jumpSystem");
  el("filterDrawerTitle").textContent = t("drawerTitle");
  el("clearAllFilteredBtn").textContent = t("restoreAll");
  el("closeFilterDrawerBtn").setAttribute("aria-label", t("closeDrawerAria"));
  el("ctxLaunchLabel").textContent = t("ctxLaunch");
  el("ctxOpenLocationLabel").textContent = t("ctxOpenLocation");
  el("categoryLegend").textContent = t("categoryLegend");
  el("ctxAddFilterLabel").textContent = t("ctxAddFilter");
  el("categoryPrevBtn").setAttribute("aria-label", t("scrollCategoriesLeft"));
  el("categoryPrevBtn").title = t("scrollCategoriesLeft");
  el("categoryNextBtn").setAttribute("aria-label", t("scrollCategoriesRight"));
  el("categoryNextBtn").title = t("scrollCategoriesRight");
  el("historyPopover").setAttribute("aria-label", t("historyTitle"));
  el("historyHeader").textContent = t("historyTitle");
  select(state.selected);
  updateFooter();
}
function toast(message, undo) {
  const container = el("toastContainer");
  while (container.children.length >= 3) {
    container.firstElementChild.remove();
  }
  const box = make("div", "toast", message);
  if (undo) {
    const b = make("button", "", t("undo"));
    b.onclick = () => {
      undo();
      box.remove();
    };
    box.append(b);
  }
  container.append(box);
  setTimeout(() => box.remove(), 3500);
}
function iconFallback(app) {
  const placeholder = make("span", "icon fallback", Array.from(app.name)[0] || "◇");
  placeholder.dataset.id = app.id;
  return placeholder;
}
let scrollingFast = false;
let scrollTimer = 0;
const positions = new WeakMap();
function onListScroll(event) {
  const area = event.currentTarget;
  const last = positions.get(area) ?? { top: 0, time: event.timeStamp - 16 };
  const distance = Math.abs(area.scrollTop - last.top);
  const elapsed = Math.min(100, Math.max(1, event.timeStamp - last.time));
  positions.set(area, { top: area.scrollTop, time: event.timeStamp });
  if (options().scrollIdleMs && (scrollingFast || distance > Math.max(80, elapsed * 2))) {
    scrollingFast = true;
    clearTimeout(scrollTimer);
    scrollTimer = setTimeout(() => {
      scrollingFast = false;
      for (const list of [...grids.values(), drawerList]) {
        for (const node of list.nodes.values()) {
          if (node.deferred && !node.closest("[hidden]")) updateImage(node, node.app);
        }
      }
    }, options().scrollIdleMs);
  }
  scheduleVirtual();
}
function icon(app, node) {
  node.deferred = !!app.icon && scrollingFast;
  const image = node.image;
  if (!app.icon || node.deferred) {
    image?.removeAttribute("src");
    return iconFallback(app);
  }
  const img = node.image ??= make("img", "icon");
  img.alt = "";
  img.loading = "lazy";
  img.fetchPriority = "low";
  img.decoding = "async";
  img.onerror = () => {
    if (img.isConnected && img.complete && !img.naturalWidth && node.app === app) {
      img.replaceWith(iconFallback(app));
    }
  };
  if (img.getAttribute("src") !== app.icon) img.src = app.icon;
  return img;
}
function updateImage(node, app) {
  const old = node.querySelector(".icon");
  const next = icon(app, node);
  if (old !== next) old?.replaceWith(next);
}
function eachCard(id, callback) {
  for (const grid of grids.values()) {
    const node = grid.nodes.get(id);
    if (node) callback(node);
  }
}
function flushIcons() {
  iconFrame = 0;
  for (const id of changedIcons) {
    const app = index.apps.get(id);
    if (!app) continue;
    eachCard(id, (node) => updateImage(node, app));
    if (!el("filterDrawer").hidden) {
      const row = drawerList.nodes.get(id);
      if (row) updateImage(row, app);
    }
  }
  changedIcons.clear();
}
function updateIcons(batch) {
  for (const [position, image] of batch) {
    const app = state.apps[position];
    if (!app) continue;
    app.icon = image;
    changedIcons.add(app.id);
  }
  // Legacy callers and the standalone WebView fixture expect immediate updates.
  if (!options().layoutFrame) flushIcons();
  else if (!iconFrame) iconFrame = requestAnimationFrame(flushIcons);
}
function highlightedText(text, hitList) {
  if (!hitList?.length) return document.createTextNode(text);
  const fragment = document.createDocumentFragment();
  const hits = new Set(hitList || []);
  let run = null,
    marked = null;
  Array.from(text).forEach((ch, i) => {
    const next = hits.has(i);
    if (next !== marked) {
      run = make(next ? "mark" : "span");
      fragment.append(run);
      marked = next;
    }
    run.append(ch);
  });
  return fragment;
}
function nameLabel(app) {
  const label = make("span", "name");
  label.append(highlightedText(app.name, state.matches.get(app.id)?.hits));
  return label;
}
function updateFooter() {
  const hint = el("footerHint");
  const previewId = state.hovered ?? state.selected;
  const app = previewId ? index.apps.get(previewId) : null;
  if (app) {
    hint.textContent = `${app.name} · ${categoryLabel(category(app))}`;
    hint.title = app.path ? `${app.name}\n${app.path}` : app.name;
    hint.classList.add("preview");
  } else {
    hint.textContent = t("footerHint");
    hint.title = "";
    hint.classList.remove("preview");
  }
  const footer = el("footerFavoriteBtn");
  footer.hidden = !state.selected;
  footer.disabled = !state.selected;
  if (state.selected) {
    const isFav = fav(state.selected);
    footer.textContent = isFav ? `★ ${t("ctxRemoveFavorite")}` : `☆ ${t("ctxAddFavorite")}`;
    footer.classList.toggle("favorited", isFav);
  } else {
    footer.classList.remove("favorited");
  }
}
function select(id) {
  const previous = state.selected;
  state.selected = id;
  for (const changed of new Set([previous, id])) {
    if (!changed) continue;
    const on = changed === id;
    eachCard(changed, (c) => {
      c.classList.toggle("selected", on);
      c.setAttribute("aria-pressed", String(on));
    });
  }
  updateFooter();
}
function place(node, x, y) {
  const bounds = node.getBoundingClientRect();
  const frame = el("workbenchWindow").getBoundingClientRect();
  const minX = Math.max(4, frame.left + 6);
  const maxX = Math.max(minX, Math.min(innerWidth, frame.right) - bounds.width - 6);
  const minY = Math.max(4, frame.top + 6);
  const maxY = Math.max(minY, Math.min(innerHeight, frame.bottom) - bounds.height - 6);
  node.style.left = `${Math.max(minX, Math.min(x, maxX))}px`;
  node.style.top = `${Math.max(minY, Math.min(y, maxY))}px`;
}
function setContext(id) {
  eachCard(state.context, (node) => node.classList.remove("context-open"));
  state.context = id;
  if (id) eachCard(id, (node) => node.classList.add("context-open"));
}
function menu(app, x, y) {
  closeHistoryPopover();
  setContext(app.id);
  el("contextAppName").textContent = app.name;
  el("contextAppMeta").textContent = source(app) + " · " + categoryLabel(category(app));
  el("contextAppPath").textContent = app.path || "";
  el("ctxFavoriteLabel").textContent = fav(app.id) ? t("ctxRemoveFavorite") : t("ctxAddFavorite");
  const manual = Object.hasOwn(state.prefs.categories, app.id);
  const suggested = index.categories.has(app.suggestedCategory)
    ? app.suggestedCategory
    : state.defaultCategory;
  const choices = ["auto", ...state.categories].map((value) => {
    const automatic = value === "auto";
    const selected = automatic ? !manual : manual && category(app) === value;
    const label = automatic
      ? t("autoCategory", categoryLabel(suggested))
      : categoryLabel(value);
    const button = make(
      "button",
      automatic ? "auto-choice" : "",
      label,
    );
    button.type = "button";
    button.title = label;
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
    ? t("ctxOpenLocationTitle")
    : t("ctxNoLocationTitle");
  el("contextMenu").hidden = false;
  place(el("contextMenu"), x, y);
}
function card(app, compact, recycled) {
  const c = recycled ?? make("button", compact ? "card compact" : "card");
  c.replaceChildren();
  c.dataset.id = app.id;
  c.title = app.name;
  c.setAttribute("aria-label", app.name);
  c.classList.toggle("selected", app.id === state.selected);
  c.classList.toggle("context-open", app.id === state.context);
  c.setAttribute("aria-pressed", String(app.id === state.selected));
  c.append(icon(app, c));
  const label = nameLabel(app);
  if (compact) {
    const d = make("div");
    d.append(label, make("small", "", categoryLabel(category(app))));
    c.append(d);
  } else {
    c.append(label);
    const match = state.query ? state.matches.get(app.id) : null;
    if (match?.categoryMatch) {
      const badge = make("small", "matchCategory");
      const hits = match.categoryHits?.length
        ? match.categoryHits
        : Array.from(match.categoryMatch, (_, i) => i);
      badge.append(highlightedText(match.categoryMatch, hits));
      c.append(badge);
    }
    if (fav(app.id)) c.append(make("span", "favoriteMark", "★"));
  }
  c.onfocus = () => select(app.id);
  c.onmouseenter = () => {
    state.hovered = app.id;
    updateFooter();
  };
  c.onmouseleave = () => {
    if (state.hovered === app.id) {
      state.hovered = null;
      updateFooter();
    }
  };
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
function updateGridLayout() {
  const area = el("gridScrollArea");
  if (!area) return;
  const style = getComputedStyle(area);
  const padX =
    (parseFloat(style.paddingLeft) || 0) + (parseFloat(style.paddingRight) || 0);
  const available = Math.max(0, area.clientWidth - padX);
  const preferred = state.gridColumns;
  if (!available) {
    document.documentElement.style.setProperty("--grid-cols", String(preferred));
    document.documentElement.style.setProperty("--frequent-cols", String(preferred));
    area.classList.toggle("dense-grid", preferred >= 9);
    return;
  }
  const densePref = preferred >= 9;
  const gap = densePref ? 8 : 10;
  const minCard = densePref ? 88 : 96;
  const maxCols = Math.max(3, Math.floor((available + gap) / (minCard + gap)));
  const cols = Math.min(preferred, maxCols);
  const cardWidth = (available - gap * (cols - 1)) / cols;
  const dense = cols >= 9 || cardWidth < 108;

  const freqAvailable = Math.max(0, available - 28);
  const maxFreqCols = Math.max(2, Math.floor((freqAvailable + 8) / (128 + 8)));
  const freqCols = Math.min(preferred, maxFreqCols);

  columns = cols;
  frequentColumns = freqCols;
  const root = document.documentElement;
  root.style.setProperty("--grid-cols", String(cols));
  root.style.setProperty("--frequent-cols", String(freqCols));
  area.classList.toggle("dense-grid", dense);
}
function updateCategoryScroll() {
  const bar = el("categoryBar");
  const tabs = el("categoryTabs");
  const prev = el("categoryPrevBtn");
  const next = el("categoryNextBtn");
  const overflowing = tabs.scrollWidth > bar.clientWidth + 1;
  prev.hidden = !overflowing;
  next.hidden = !overflowing;
  if (!overflowing) {
    tabs.scrollLeft = 0;
    tabs.classList.remove("fade-left", "fade-right");
    prev.disabled = true;
    next.disabled = true;
    return;
  }
  const maxScroll = Math.max(0, tabs.scrollWidth - tabs.clientWidth);
  const leftEdge = tabs.scrollLeft <= 1;
  const rightEdge = tabs.scrollLeft >= maxScroll - 1;
  prev.disabled = leftEdge;
  next.disabled = rightEdge;
  tabs.classList.toggle("fade-left", !leftEdge);
  tabs.classList.toggle("fade-right", !rightEdge);
}
function scrollCategories(direction) {
  const tabs = el("categoryTabs");
  const step = Math.max(160, Math.round(tabs.clientWidth * 0.65));
  tabs.scrollBy({ left: direction * step, behavior: "smooth" });
}
function scrollActiveCategoryIntoView(smooth = true) {
  const tabs = el("categoryTabs");
  const active = tabs.querySelector('[aria-pressed="true"]');
  if (active && tabs.scrollWidth > tabs.clientWidth + 1) {
    active.scrollIntoView({
      behavior: smooth ? "smooth" : "auto",
      block: "nearest",
      inline: "nearest",
    });
  }
  updateCategoryScroll();
}
function paintTabs() {
  const base = scopeApps();
  const counts = new Map();
  for (const app of base) {
    const key = category(app);
    counts.set(key, (counts.get(key) ?? 0) + 1);
  }
  document
    .querySelectorAll("[data-scope]")
    .forEach((b) =>
      b.setAttribute("aria-pressed", String(b.dataset.scope === state.scope)),
    );
  const tabs = el("categoryTabs");
  const prevScroll = tabs.scrollLeft;
  tabs.replaceChildren(
    ...allCategories().map((cat, i) => {
      const b = make("button", "", categoryLabel(cat));
      b.type = "button";
      b.setAttribute("aria-pressed", String(state.category === cat));
      b.append(
        make(
          "small",
          "",
          i ? counts.get(cat) ?? 0 : base.length,
        ),
      );
      b.onclick = () => {
        state.category = cat;
        render();
        scrollActiveCategoryIntoView();
      };
      return b;
    }),
  );
  tabs.scrollLeft = prevScroll;
  updateCategoryScroll();
}
// A grid owns exactly its mounted cards. Dropping a row also drops its listeners and icon references.
function newList(element, compact = false) {
  return { element, compact, nodes: new Map(), pool: [], items: [], virtual: false };
}
function wantsVirtual(length, viewportRows, cols) {
  const base = options().incremental === false ? 0 : options().virtualThreshold ?? 0;
  const threshold = options().dynamicThreshold ? Math.min(base, (viewportRows + 8) * cols) : base;
  return threshold > 0 && length >= threshold;
}
function setGrid(element, items, compact = false) {
  let grid = grids.get(element);
  if (!grid) {
    grid = newList(element, compact);
    grids.set(element, grid);
  }
  grid.items = items;
  grid.virtual = !compact && wantsVirtual(items.length, Math.ceil(el("gridScrollArea").clientHeight / 118), columns);
  grid.positions = grid.virtual ? new Map(items.map((a, i) => [a.id, i])) : null;
  if (grid.virtual) {
    grid.range = null;
    layoutVirtual(grid);
    scheduleVirtual();
  } else {
    element.style.height = "";
    element.style.gridAutoRows = "";
    reconcile(grid, items);
  }
}
// Both views retain matching nodes, then bind departures to newly visible IDs. The pool
// belongs to the view, so a recycled restore button can never inherit launch behavior.
function reconcile(grid, items) {
  const { element, nodes, pool, compact } = grid;
  const start = performance.now();
  const next = new Map();
  const wanted = new Set(items.map((app) => app.id));
  const limit = options().incremental === false ? 0 : options().poolSize ?? 0;
  let reused = 0;
  for (const [id, node] of nodes) {
    if (wanted.has(id)) continue;
    node.remove();
    if (node.image) {
      node.image.onerror = null;
      node.image.removeAttribute("src");
    }
    if (pool.length < limit) pool.push(node);
  }
  let cursor = element.firstElementChild;
  for (const app of items) {
    let node = nodes.get(app.id);
    const label = grid.drawer ? state.lang + category(app) : compact ? categoryLabel(category(app)) : "";
    const match = grid.drawer ? null : state.matches.get(app.id);
    if (options().incremental === false || node?.app !== app || node.match !== match || node.label !== label) {
      const recycled = node ?? pool.pop();
      if (recycled) reused++;
      node = grid.drawer ? restoreRow(app, recycled) : card(app, compact, recycled);
      node.app = app;
      node.match = match;
      node.label = label;
    } else if (node.deferred && !scrollingFast) updateImage(node, app);
    if (grid.virtual) {
      const position = grid.positions.get(app.id);
      const cols = grid.drawer ? 1 : columns;
      node.style.gridRow = String(1 + Math.floor(position / cols));
      node.style.gridColumn = String(1 + position % cols);
    } else if (node.style.gridRow) {
      node.style.gridRow = "";
      node.style.gridColumn = "";
    }
    if (node !== cursor) element.insertBefore(node, cursor);
    else cursor = cursor.nextElementSibling;
    next.set(app.id, node);
  }
  grid.nodes = next;
  if (reused) measure("ui.reused", start, reused);
}
function visibleRange(grid, first, end, cols, target = -1) {
  const { element, items } = grid;
  if (target < 0 && grid.range?.first === first && grid.range.end === end && grid.range.cols === cols) return;
  grid.range = { first, end, cols };
  const visible = items.slice(first, end);
  const active = document.activeElement?.closest(".card,.restoreRow");
  const focused = active?.parentElement === element ? grid.positions.get(active.dataset.id) : -1;
  // Keep focus and pending navigation reachable outside the current viewport.
  for (const pos of new Set([grid.drawer ? -1 : 0, focused, target])) {
    if (items[pos] && (pos < first || pos >= end)) visible.push(items[pos]);
  }
  visible.sort((a, b) => grid.positions.get(a.id) - grid.positions.get(b.id));
  reconcile(grid, visible);
}
function layoutVirtual(grid, target = -1) {
  const { element, items } = grid;
  if (element.closest("[hidden]")) return;
  const area = el("gridScrollArea");
  const dense = area.classList.contains("dense-grid");
  const gap = dense ? 8 : 10;
  const width = (element.clientWidth - gap * (columns - 1)) / columns;
  const row = dense ? 110 : Math.max(124, width);
  const pitch = row + gap;
  const height = Math.ceil(items.length / columns) * pitch - gap;
  element.style.height = height + "px";
  element.style.gridAutoRows = row + "px";
  const offset = area.getBoundingClientRect().top - element.getBoundingClientRect().top;
  const first = Math.max(0, Math.floor(offset / pitch) - 3) * columns;
  const end = Math.max(0, Math.ceil((offset + area.clientHeight) / pitch) + 3) * columns;
  visibleRange(grid, first, end, columns, target);
}
function refreshVirtual() {
  virtualFrame = 0;
  layoutDrawer();
  for (const grid of grids.values()) if (grid.virtual) layoutVirtual(grid);
}
function scheduleVirtual() {
  if (!virtualFrame) virtualFrame = requestAnimationFrame(refreshVirtual);
}
function scheduleLayout() {
  resizeBounds = null;
  if (layoutFrame) return;
  const apply = () => {
    layoutFrame = 0;
    updateGridLayout();
    updateCategoryScroll();
    refreshVirtual();
  };
  if (options().layoutFrame === false) apply();
  else layoutFrame = requestAnimationFrame(apply);
}
function renderBrowse(found) {
  const limit = Math.max(0, state.frequentLimit);
  const top = limit && state.scope === "all" && state.category === ALL_CATEGORY
    ? scopeApps()
        .filter((a) => uses(a) > 0)
        .sort((a, b) => uses(b) - uses(a))
        .slice(0, limit)
    : [];
  el("frequentBarSection").hidden = !(
    limit > 0 &&
    state.scope === "all" &&
    state.category === ALL_CATEGORY &&
    top.length
  );
  el("frequentBarCount").textContent = `${top.length} / ${limit}`;
  setGrid(el("frequentBarGrid"), top, true);
  for (const [kind, prefix, title, jump] of [
    ["user", "userInstalled", t("userGroup"), "jumpUserBtn"],
    ["system", "systemInstalled", t("systemGroup"), "jumpSystemBtn"],
  ]) {
    const items = found.filter((a) => a.system === (kind === "system"));
    el(prefix + "Section").hidden = !items.length;
    const button = el(prefix + "Section").querySelector("button");
    button.setAttribute("aria-expanded", String(!state.collapsed[kind]));
    el(kind + "GroupTitle").textContent = `${title} (${items.length})`;
    const grid = el(prefix + "Grid");
    grid.hidden = state.collapsed[kind];
    setGrid(grid, grid.hidden ? [] : items);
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
    ? t("scanning")
    : waitingForResults
      ? t("searching")
      : t("appCount", resultCount);
}
const drawerList = newList(el("filteredListContainer"));
drawerList.drawer = true;
const drawerPitch = 66;
function restoreRow(app, recycled) {
  const row = recycled ?? make("div", "restoreRow");
  row.dataset.id = app.id;
  const info = make("div");
  const name = make("strong", "", app.name);
  name.title = app.name;
  info.append(name, make("small", "", source(app) + " · " + categoryLabel(category(app))));
  const button = make("button", "restore", t("restoreOne"));
  button.onclick = () => send("restore", { id: app.id });
  row.replaceChildren(icon(app, row), info, button);
  return row;
}
function layoutDrawer(target = -1) {
  const { element, virtual } = drawerList;
  if (!virtual || el("filterDrawer").hidden) return;
  const first = Math.max(0, Math.floor(element.scrollTop / drawerPitch) - 4);
  const end = Math.ceil((element.scrollTop + element.clientHeight) / drawerPitch) + 4;
  visibleRange(drawerList, first, end, 1, target);
}
function paintFiltered() {
  const filtered = state.apps.filter((app) => hidden(app.id));
  el("filteredCountBadge").textContent = filtered.length;
  el("drawerCountBadge").textContent = filtered.length;
  el("clearAllFilteredBtn").disabled = !filtered.length;
  if (el("filterDrawer").hidden) return;
  const list = drawerList;
  const area = list.element;
  area.querySelector(":scope > small")?.remove();
  list.items = filtered;
  list.virtual = options().virtualDrawer && wantsVirtual(filtered.length, Math.ceil(area.clientHeight / drawerPitch), 1);
  list.range = null;
  list.positions = list.virtual ? new Map(filtered.map((a, i) => [a.id, i])) : null;
  area.classList.toggle("virtualDrawer", !!list.virtual);
  area.style.gridTemplateRows = list.virtual ? `repeat(${filtered.length}, ${drawerPitch}px)` : "";
  if (list.virtual) layoutDrawer();
  else reconcile(list, filtered);
  if (!filtered.length) area.append(make("small", "", t("noFiltered")));
}
drawerList.element.addEventListener("scroll", onListScroll, { passive: true });
drawerList.element.addEventListener("keydown", (event) => {
  if (!drawerList.virtual || event.key !== "Tab") return;
  const row = event.target.closest(".restoreRow");
  if (!row) return;
  const next = drawerList.positions.get(row.dataset.id) + (event.shiftKey ? -1 : 1);
  const app = drawerList.items[next];
  if (!app) return;
  event.preventDefault();
  layoutDrawer(next);
  drawerList.nodes.get(app.id)?.querySelector("button").focus();
});
function paintResults() {
  const start = performance.now();
  state.hovered = null;
  const found = waitingForResults ? [] : visible();
  const searching = !!state.query;
  el("groupedListsContainer").hidden = searching;
  el("sourceJumps").hidden = searching;
  const grid = el("searchGrid");
  grid.hidden = !searching;
  if (searching) {
    el("frequentBarSection").hidden = true;
    setGrid(grid, found);
    select(found[0]?.id ?? null);
  } else {
    setGrid(grid, []);
    renderBrowse(found);
    select(found.some((app) => app.id === state.selected) ? state.selected : null);
  }
  measure("ui.render", start, found.length);
  resultCount = found.length;
  paintStatus();
}
function render() {
  paintTabs();
  paintResults();
}
let searchTimer = 0;
let queryStart = 0;
function sendSearch() {
  searchTimer = 0;
  if (waitingForResults) send("search", { query: state.query, request });
}
// The public results event stays atomic. Retire partial batches on every query/catalog change.
let incoming = [];
window.workbenchPart = (ticket, offset, last, rows) => {
  if (!waitingForResults || ticket !== request || incoming.length !== offset) return;
  const append = (position, score, hits, categoryMatch, categoryHits) => {
    const item = { id: state.apps[position].id, score, hits };
    if (categoryMatch != null) Object.assign(item, { categoryMatch, categoryHits });
    incoming.push(item);
  };
  if (typeof rows[0] === "number") {
    const [first, count, score, hits, label, categoryHits] = rows;
    for (let i = 0; i < count; i++) append(first + i, score, hits, label, categoryHits);
  } else {
    for (const row of rows) append(...row);
  }
  if (last) {
    const items = incoming;
    incoming = [];
    window.workbenchEvent("results", { request: ticket, items });
  }
};
function requestResults() {
  incoming = [];
  clearTimeout(searchTimer);
  searchTimer = 0;
  request++;
  waitingForResults = !!state.query;
  state.matches.clear();
  if (!waitingForResults && options().searchMs !== undefined && queryStart) {
    // Cancel pending scoring and clear the native launch-history query on Escape.
    send("search", { query: "", request });
    queryStart = 0;
  }
  if (waitingForResults) {
    queryStart = performance.now();
    const delay = options().searchMs ?? 0;
    if (delay && !pendingLaunch) searchTimer = setTimeout(sendSearch, delay);
    else sendSearch();
  }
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
  closeHistoryPopover();
  state.scope = "all";
  state.category = ALL_CATEGORY;
  el("searchInput").value = "";
  select(null);
  state.hovered = null;
  paintTabs();
  el("categoryTabs").scrollLeft = 0;
  updateCategoryScroll();
  search();
  el("searchInput").focus();
}
function closeHistoryPopover() {
  el("historyPopover").hidden = true;
}
function openHistoryPopover() {
  closeMenu();
  const list = el("historyList");
  const history = Array.isArray(state.prefs.history) ? state.prefs.history : [];
  if (history.length) {
    list.replaceChildren(
      ...history.map((query) => {
        const btn = make("button", "", query);
        btn.type = "button";
        btn.role = "option";
        btn.title = query;
        btn.onclick = () => {
          const field = el("searchInput");
          field.value = query;
          state.historyIndex = -1;
          closeHistoryPopover();
          search();
          field.focus({ preventScroll: true });
        };
        return btn;
      }),
    );
  } else {
    list.replaceChildren(make("div", "historyEmpty", t("historyEmpty")));
  }
  el("historyPopover").hidden = false;
}
function toggleHistoryPopover() {
  if (el("historyPopover").hidden) openHistoryPopover();
  else closeHistoryPopover();
}
function cycleHistory(step) {
  const history = Array.isArray(state.prefs.history) ? state.prefs.history : [];
  if (!history.length) return;
  const field = el("searchInput");
  if (state.historyIndex === -1) {
    state.historyDraft = field.value;
  }
  const nextIndex = state.historyIndex + step;
  if (nextIndex < 0) {
    state.historyIndex = -1;
    field.value = state.historyDraft;
  } else if (nextIndex < history.length) {
    state.historyIndex = nextIndex;
    field.value = history[nextIndex];
  } else {
    return;
  }
  field.focus({ preventScroll: true });
  field.setSelectionRange(field.value.length, field.value.length);
  pendingLaunch = false;
  state.query = field.value.trim();
  el("clearSearchBtn").hidden = !field.value;
  requestResults();
}
function closeMenu() {
  el("contextMenu").hidden = true;
  setContext(null);
}
function drawer(open, returnFocus = true) {
  closeMenu();
  closeHistoryPopover();
  el("drawerBackdrop").hidden = !open;
  el("filterDrawer").hidden = !open;
  el("workbenchWindow")
    .querySelectorAll(":scope > :not(#filterDrawer):not(#drawerBackdrop)")
    .forEach((n) => (n.inert = open));
  if (open) {
    state.hovered = null;
    updateFooter();
    paintFiltered();
    el("closeFilterDrawerBtn").focus();
  } else {
    drawerList.nodes.clear();
    drawerList.pool.length = 0;
    drawerList.items = [];
    drawerList.positions = null;
    drawerList.virtual = false;
    drawerList.element.style.gridTemplateRows = "";
    drawerList.element.classList.remove("virtualDrawer");
    el("filteredListContainer").replaceChildren();
    if (returnFocus) el("openFilterDrawerBtn").focus();
  }
}
function sameFields(a, b) {
  const keys = Object.keys(a);
  return keys.length === Object.keys(b).length && keys.every((key) => a[key] === b[key]);
}
window.workbenchEvent = (type, data) => {
  switch (type) {
    case "config":
      if (data?.lang === "zh" || data?.lang === "en") {
        state.lang = data.lang;
      }
      if (data?.theme === "auto" || data?.theme === "light" || data?.theme === "dark") {
        state.theme = data.theme;
        applyTheme();
      }
      if (typeof data?.transparentFrame === "boolean") {
        resizeBounds = null;
        document.documentElement.classList.toggle("transparent-frame", data.transparentFrame);
        updateGridLayout();
        updateCategoryScroll();
      }
      if (Array.isArray(data?.categories) && data.categories.length) {
        state.categories = data.categories;
      }
      index.categories = new Set(state.categories);
      if (typeof data?.defaultCategory === "string" && data.defaultCategory) {
        state.defaultCategory = data.defaultCategory;
      }
      if (Number.isInteger(data?.frequentLimit) && data.frequentLimit >= 0 && data.frequentLimit <= 21) {
        state.frequentLimit = data.frequentLimit;
      }
      if (Number.isInteger(data?.gridColumns) && data.gridColumns >= 4 && data.gridColumns <= 10) {
        state.gridColumns = data.gridColumns;
      }
      if (data?.hotkeys && typeof data.hotkeys === "object") {
        state.hotkeys = data.hotkeys;
      }
      if (
        state.category !== ALL_CATEGORY &&
        !index.categories.has(state.category)
      ) {
        state.category = ALL_CATEGORY;
      }
      applyLocale();
      updateGridLayout();
      paintTabs();
      scrollActiveCategoryIntoView(false);
      if (state.query) requestResults();
      else paintResults();
      paintFiltered();
      break;
    case "catalog":
      if (changedIcons.size) {
        cancelAnimationFrame(iconFrame);
        flushIcons();
      }
      // Reuse unchanged app objects so a partial catalog update can retain card identity.
      state.apps = data.map((app) => {
        const previous = index.apps.get(app.id);
        return previous && sameFields(previous, app) ? previous : app;
      });
      index.apps = new Map(state.apps.map((app) => [app.id, app]));
      if (firstCatalog && options().perf) {
        firstCatalog = false;
        requestAnimationFrame(() => measure("startup.first_render", pageStarted, data.length));
      }
      scoped = null;
      closeMenu();
      paintFiltered();
      paintTabs();
      requestResults();
      break;
    case "preferences": {
      const previous = state.prefs;
      const oldFavorites = index.favorites;
      state.prefs = data;
      index.favorites = new Set(data.favorites);
      index.hidden = new Set(data.hidden);
      scoped = null;
      for (const id of new Set([...oldFavorites, ...index.favorites])) {
        if (oldFavorites.has(id) === fav(id)) continue;
        eachCard(id, (node) => {
          if (node.classList.contains("compact")) return;
          if (fav(id)) node.append(make("span", "favoriteMark", "★"));
          else node.querySelector(".favoriteMark")?.remove();
        });
      }
      const favoritesChanged = !sameFields(previous.favorites, data.favorites);
      if (favoritesChanged && options().incremental !== false && state.scope !== "favorite" &&
          sameFields(previous.hidden, data.hidden) && sameFields(previous.categories, data.categories) &&
          sameFields(previous.launches, data.launches)) {
        updateFooter();
        break;
      }
      paintFiltered();
      paintTabs();
      requestResults();
      break;
    }
    case "icons":
      updateIcons(data);
      break;
    case "results":
      if (!waitingForResults || data.request !== request) return;
      waitingForResults = false;
      state.matches = new Map();
      for (const item of data.items) state.matches.set(item.id, item);
      paintResults();
      measure("ui.input_to_results", queryStart, data.items.length);
      if (options().perf) {
        const start = queryStart;
        const count = data.items.length;
        const current = request;
        requestAnimationFrame(() => {
          if (current === request) measure("ui.input_to_frame", start, count);
        });
      }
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
      closeHistoryPopover();
      const field = el("searchInput");
      field.focus({ preventScroll: true });
      field.select();
      break;
  }
};
el("logoResetBtn").onclick = reset;
el("resetFiltersBtn").onclick = reset;
el("searchInput").oninput = () => {
  state.historyIndex = -1;
  search();
};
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
el("drawerBackdrop").onclick = () => drawer(false);
el("clearAllFilteredBtn").onclick = () => send("restoreAll");
el("categoryPrevBtn").onclick = () => scrollCategories(-1);
el("categoryNextBtn").onclick = () => scrollCategories(1);
el("categoryBar").addEventListener(
  "wheel",
  (e) => {
    const tabs = el("categoryTabs");
    if (tabs.scrollWidth <= tabs.clientWidth + 1) return;
    const delta = Math.abs(e.deltaY) >= Math.abs(e.deltaX) ? e.deltaY : e.deltaX;
    if (!delta) return;
    e.preventDefault();
    tabs.scrollLeft += delta;
  },
  { passive: false },
);
el("categoryTabs").addEventListener("scroll", updateCategoryScroll, {
  passive: true,
});
el("categoryTabs").addEventListener("focusin", (e) => {
  const button = e.target.closest("button");
  const tabs = el("categoryTabs");
  if (button && tabs.scrollWidth > tabs.clientWidth + 1) {
    button.scrollIntoView({ behavior: "smooth", block: "nearest", inline: "nearest" });
  }
});
if (typeof ResizeObserver === "function") {
  new ResizeObserver(scheduleLayout).observe(el("categoryBar"));
  new ResizeObserver(scheduleLayout).observe(el("gridScrollArea"));
}
window.addEventListener("resize", scheduleLayout);
el("gridScrollArea").addEventListener("scroll", onListScroll, { passive: true });
document.addEventListener("click", (e) => {
  if (!el("contextMenu").contains(e.target)) closeMenu();
  if (!el("historyPopover").contains(e.target) && e.target !== el("searchInput")) {
    closeHistoryPopover();
  }
});
el("gridScrollArea").onscroll = () => {
  closeMenu();
};
el("gridScrollArea").addEventListener("mouseleave", () => {
  if (state.hovered !== null) {
    state.hovered = null;
    updateFooter();
  }
});
document.addEventListener("contextmenu", (e) => e.preventDefault());
function visibleGrids() {
  const ids = state.query ? ["searchGrid"] : ["frequentBarGrid", "userInstalledGrid", "systemInstalledGrid"];
  return ids.map((id) => grids.get(el(id))).filter((grid) =>
    grid?.items.length && !grid.element.closest("[hidden]"));
}
function appAt(position) {
  for (const grid of visibleGrids()) {
    if (position < grid.items.length) return grid.items[position];
    position -= grid.items.length;
  }
}
function launchFirst() {
  const first = appAt(0);
  if (first) send("launch", { id: first.id });
}
function firstCard() {
  const grid = visibleGrids()[0];
  return grid?.nodes.get(grid.items[0].id);
}
function visibleCards() {
  return visibleGrids().flatMap((grid) => Array.from(grid.nodes.values()));
}
function navigateGrid(active, key, pages = 0) {
  const groups = visibleGrids();
  const grid = grids.get(active?.parentElement) ?? groups[0];
  if (!grid) return;
  const position = active?.dataset.id ? grid.positions?.get(active.dataset.id) ?? grid.items.findIndex((a) => a.id === active.dataset.id) : 0;
  const current = Math.max(0, position);
  const cols = grid.compact ? frequentColumns : columns;
  const direction = key === "ArrowUp" || key === "ArrowLeft" ? -1 : 1;
  const vertical = key === "ArrowUp" || key === "ArrowDown";
  let next = current + direction;
  if (vertical) {
    const row = Math.floor(current / cols) + direction * Math.max(1, pages);
    if (row >= 0 && row * cols < grid.items.length) {
      next = Math.min(row * cols + current % cols, grid.items.length - 1);
    } else if (pages) {
      next = direction < 0 ? -1 : grid.items.length;
    } else if (groups[groups.indexOf(grid) + direction]) {
      next = direction < 0 ? -1 : grid.items.length;
    }
  }
  let destination = grid;
  if (next < 0 || next >= grid.items.length) {
    destination = groups[groups.indexOf(grid) + direction];
    if (!destination) {
      destination = grid;
      next = direction < 0 ? 0 : grid.items.length - 1;
    } else {
      const width = destination.compact ? frequentColumns : columns;
      const last = destination.items.length - 1;
      const start = direction < 0 ? Math.floor(last / width) * width : 0;
      next = vertical ? Math.min(last, start + current % cols, start + width - 1) : direction < 0 ? last : 0;
    }
  }
  if (destination.virtual) layoutVirtual(destination, next);
  destination.nodes.get(destination.items[next].id)?.focus();
}
function targetAppId() {
  return (
    document.activeElement?.closest(".card")?.dataset.id ??
    state.selected ??
    firstCard()?.dataset.id ??
    null
  );
}
function targetCard(id) {
  if (!id) return null;
  const active = document.activeElement?.closest(".card");
  if (active && active.dataset.id === id) return active;
  for (const grid of visibleGrids()) {
    if (grid.nodes.has(id)) return grid.nodes.get(id);
  }
  return null;
}
function openContextMenuForTarget() {
  const id = targetAppId();
  if (!id) return;
  const app = index.apps.get(id);
  if (!app) return;
  const cardNode = targetCard(id);
  const rect = cardNode?.getBoundingClientRect();
  const x = rect ? Math.round(rect.left + rect.width * 0.55) : 120;
  const y = rect ? Math.round(rect.top + rect.height * 0.55) : 120;
  menu(app, x, y);
  el("contextMenu").querySelector("button:not(:disabled)")?.focus({ preventScroll: true });
}
function pageGrid(direction) {
  const area = el("gridScrollArea");
  const step = Math.max(120, Math.round(area.clientHeight * 0.85));
  if (visibleGrids().some((grid) => grid.virtual) && (state.query || document.activeElement?.closest(".card"))) {
    const row = (document.activeElement?.closest(".card") ?? firstCard())?.offsetHeight || 124;
    navigateGrid(document.activeElement, direction > 0 ? "ArrowDown" : "ArrowUp", Math.ceil(step / (row + 10)));
    return;
  }
  area.scrollBy({ top: direction * step, behavior: "smooth" });
  const cards = visibleCards();
  if (!cards.length) return;
  const active = document.activeElement?.closest(".card");
  if (!active && !state.query) return;
  const origin = (active ?? cards[0]).getBoundingClientRect();
  const targetTop = origin.top + direction * step;
  let best = cards[0];
  let bestScore = Infinity;
  for (const c of cards) {
    const rect = c.getBoundingClientRect();
    const score = Math.abs(rect.top - targetTop) * 10 + Math.abs(rect.left - origin.left);
    if (score < bestScore) {
      bestScore = score;
      best = c;
    }
  }
  best.focus({ preventScroll: true });
}
function matchesCombo(e, combo) {
  if (!combo || typeof combo.key !== "string" || !combo.key) return false;
  if (
    e.ctrlKey !== !!combo.ctrl ||
    e.shiftKey !== !!combo.shift ||
    e.altKey !== !!combo.alt ||
    e.metaKey !== !!combo.meta
  ) {
    return false;
  }
  const key = combo.key;
  if (key.length === 1) {
    if (/^[a-z]$/i.test(key)) {
      return e.key.toLowerCase() === key.toLowerCase() || e.code === `Key${key.toUpperCase()}`;
    }
    if (/^[0-9]$/.test(key)) {
      return e.key === key || e.code === `Digit${key}` || e.code === `Numpad${key}`;
    }
    if (key === "+") {
      return e.key === "+" || e.key === "=" || e.code === "Equal" || e.code === "NumpadAdd";
    }
    if (key === "-") {
      return e.key === "-" || e.code === "Minus" || e.code === "NumpadSubtract";
    }
    if (key === "[") return e.key === "[" || e.code === "BracketLeft";
    if (key === "]") return e.key === "]" || e.code === "BracketRight";
    return e.key === key;
  }
  return e.key === key;
}
function matchesOpenResultDigit(e, openResult) {
  if (!openResult) return null;
  if (
    e.ctrlKey !== !!openResult.ctrl ||
    e.shiftKey !== !!openResult.shift ||
    e.altKey !== !!openResult.alt ||
    e.metaKey !== !!openResult.meta
  ) {
    return null;
  }
  const match = e.code?.match(/^(?:Digit|Numpad)([1-9])$/) || e.key?.match(/^([1-9])$/);
  return match ? Number(match[1]) : null;
}
function navigatePopup(container, key) {
  const buttons = [...container.querySelectorAll("button:not(:disabled)")];
  if (!buttons.length) return;
  const idx = buttons.indexOf(document.activeElement);
  const delta = key === "ArrowDown" ? 1 : -1;
  const next = idx === -1 ? (delta > 0 ? 0 : buttons.length - 1) : (idx + delta + buttons.length) % buttons.length;
  buttons[next].focus();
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
  if (matchesCombo(e, state.hotkeys.settingWindow)) {
    e.preventDefault();
    pendingLaunch = false;
    if (!e.repeat) send("openSettings");
    return;
  }
  if (e.key === "Escape") {
    e.preventDefault();
    if (e.repeat) return;
    pendingLaunch = false;
    if (!el("historyPopover").hidden) closeHistoryPopover();
    else if (!el("contextMenu").hidden) closeMenu();
    else if (!el("filterDrawer").hidden) drawer(false);
    else if (field.value) {
      drawer(false, false);
      clearSearch();
    } else send("hide");
    return;
  }
  if (!el("filterDrawer").hidden) return;
  if (!el("contextMenu").hidden) {
    if (
      matchesCombo(e, state.hotkeys.openContextMenu) ||
      (e.shiftKey && !e.ctrlKey && !e.altKey && !e.metaKey && e.key === "Enter")
    ) {
      e.preventDefault();
      if (!e.repeat) closeMenu();
      return;
    }
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      navigatePopup(el("contextMenu"), e.key);
    }
    return;
  }
  if (!el("historyPopover").hidden) {
    if (matchesCombo(e, state.hotkeys.openHistory)) {
      e.preventDefault();
      if (!e.repeat) closeHistoryPopover();
      return;
    }
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      navigatePopup(el("historyList"), e.key);
      return;
    }
  }
  if (matchesCombo(e, state.hotkeys.openHistory)) {
    e.preventDefault();
    if (!e.repeat) toggleHistoryPopover();
    return;
  }
  if (matchesCombo(e, state.hotkeys.cycleHistoryUp)) {
    e.preventDefault();
    if (!e.repeat) cycleHistory(1);
    return;
  }
  if (matchesCombo(e, state.hotkeys.cycleHistoryDown)) {
    e.preventDefault();
    if (!e.repeat) cycleHistory(-1);
    return;
  }
  if (matchesCombo(e, state.hotkeys.openContextMenu)) {
    e.preventDefault();
    if (!e.repeat) openContextMenuForTarget();
    return;
  }
  if (matchesCombo(e, state.hotkeys.selectPrevPage)) {
    e.preventDefault();
    pageGrid(-1);
    return;
  }
  if (matchesCombo(e, state.hotkeys.selectNextPage)) {
    e.preventDefault();
    pageGrid(1);
    return;
  }
  const digit = matchesOpenResultDigit(e, state.hotkeys.openResult);
  if (digit !== null) {
    e.preventDefault();
    if (!e.repeat) {
      const target = appAt(digit - 1);
      if (target) send("launch", { id: target.id });
    }
    return;
  }
  if (e.ctrlKey && !e.shiftKey && !e.altKey && !e.metaKey && e.key === "F12") {
    e.preventDefault();
    if (!e.repeat) send("toggleGameMode");
    return;
  }
  if (e.ctrlKey && !e.shiftKey && !e.altKey && !e.metaKey && (e.code === "KeyR" || e.key.toLowerCase() === "r")) {
    e.preventDefault();
    if (!e.repeat) {
      if (state.query) requestResults();
      else send("refresh");
    }
    return;
  }
  if (!e.ctrlKey && !e.shiftKey && !e.altKey && !e.metaKey && e.key === "F5") {
    e.preventDefault();
    if (!e.repeat) send("refresh");
    return;
  }
  if (e.ctrlKey && !e.shiftKey && !e.altKey && !e.metaKey && (e.key === "[" || e.code === "BracketLeft")) {
    e.preventDefault();
    send("adjustSize", { dw: -80, dh: 0 });
    return;
  }
  if (e.ctrlKey && !e.shiftKey && !e.altKey && !e.metaKey && (e.key === "]" || e.code === "BracketRight")) {
    e.preventDefault();
    send("adjustSize", { dw: 80, dh: 0 });
    return;
  }
  if (e.ctrlKey && !e.shiftKey && !e.altKey && !e.metaKey && (e.key === "+" || e.key === "=" || e.code === "Equal" || e.code === "NumpadAdd")) {
    e.preventDefault();
    send("adjustSize", { dw: 0, dh: 60 });
    return;
  }
  if (e.ctrlKey && !e.shiftKey && !e.altKey && !e.metaKey && (e.key === "-" || e.code === "Minus" || e.code === "NumpadSubtract")) {
    e.preventDefault();
    send("adjustSize", { dw: 0, dh: -60 });
    return;
  }
  if (e.ctrlKey && e.shiftKey && !e.altKey && !e.metaKey && (e.code === "KeyC" || e.key.toLowerCase() === "c")) {
    const id = targetAppId();
    if (id) {
      e.preventDefault();
      if (!e.repeat) send("copyPath", { id });
      return;
    }
  }
  if (e.key === "Enter") {
    if (e.ctrlKey && e.shiftKey && !e.altKey && !e.metaKey) {
      const id = targetAppId();
      if (id) {
        e.preventDefault();
        if (!e.repeat) send("launchAdmin", { id });
      }
      return;
    }
    if (e.ctrlKey && !e.shiftKey && !e.altKey && !e.metaKey) {
      const id = targetAppId();
      const app = id ? index.apps.get(id) : null;
      if (app) {
        e.preventDefault();
        if (!e.repeat) {
          if (app.canLocate) send("locate", { id: app.id });
          else toast(t("ctxNoLocationTitle"));
        }
      }
      return;
    }
    if (!e.ctrlKey && e.shiftKey && !e.altKey && !e.metaKey) {
      e.preventDefault();
      if (!e.repeat) openContextMenuForTarget();
      return;
    }
    if (!e.ctrlKey && !e.shiftKey && e.altKey && !e.metaKey) {
      const id = targetAppId();
      if (id) {
        e.preventDefault();
        if (!e.repeat) {
          const rect = targetCard(id)?.getBoundingClientRect();
          const x = rect ? Math.round(rect.left + rect.width / 2) : 120;
          const y = rect ? Math.round(rect.top + rect.height / 2) : 120;
          send("nativeMenu", { id, x, y });
        }
      }
      return;
    }
  }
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
    state.historyIndex = -1;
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
    else if (waitingForResults) {
      pendingLaunch = true;
      if (searchTimer) {
        clearTimeout(searchTimer);
        sendSearch();
      }
    }
    else launchFirst();
    e.preventDefault();
    return;
  }
  if (!["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"].includes(e.key)) return;
  if (input && e.key !== "ArrowDown" && !(state.query && e.key === "ArrowUp")) return;
  if ((options().incremental || visibleGrids().some((grid) => grid.virtual)) && (active || state.query)) {
    navigateGrid(active, e.key);
    e.preventDefault();
    return;
  }
  const buttons = visibleCards();
  if (!buttons.length) return;
  const next = input && !state.query ? buttons[0] : adjacentCard(buttons, active ?? buttons[0], e.key);
  next.focus();
  e.preventDefault();
});
const RESIZE_CURSORS = {
  1: "ew-resize",
  2: "ew-resize",
  3: "ns-resize",
  4: "nwse-resize",
  5: "nesw-resize",
  6: "ns-resize",
  7: "nesw-resize",
  8: "nwse-resize",
};
let resizeBounds;
function resizeEdge(clientX, clientY, target) {
  if (!el("contextMenu").hidden && target?.closest?.("#contextMenu")) {
    return 0;
  }
  const rect = resizeBounds ??= el("workbenchWindow").getBoundingClientRect();
  const outerGrip = 6;
  const innerGrip = 5;
  if (
    clientX < rect.left - outerGrip ||
    clientX > rect.right + outerGrip ||
    clientY < rect.top - outerGrip ||
    clientY > rect.bottom + outerGrip
  ) {
    return 0;
  }
  const left = clientX <= rect.left + innerGrip;
  const right = clientX >= rect.right - innerGrip;
  const top = clientY <= rect.top + innerGrip;
  const bottom = clientY >= rect.bottom - innerGrip;
  return top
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
}
let cursorEdge = 0;
function setResizeCursor(edge) {
  if (cursorEdge === edge) return;
  cursorEdge = edge;
  if (edge) {
    document.documentElement.dataset.resize = RESIZE_CURSORS[edge];
  } else {
    delete document.documentElement.dataset.resize;
  }
}
document.addEventListener("mousemove", (event) => {
  setResizeCursor(resizeEdge(event.clientX, event.clientY, event.target));
});
document.addEventListener("mouseleave", () => setResizeCursor(0));
window.addEventListener("blur", () => setResizeCursor(0));
// Win32 supplies native resizing for the borderless surface.
document.addEventListener(
  "mousedown",
  (event) => {
    if (event.button !== 0) return;
    resizeBounds = null;
    const edge = resizeEdge(event.clientX, event.clientY, event.target);
    if (edge) {
      event.preventDefault();
      event.stopPropagation();
      send("resize", { edge });
    } else if (
      document.documentElement.classList.contains("transparent-frame") &&
      !event.target.closest("#workbenchWindow, #contextMenu, #toastContainer")
    ) {
      if (!el("filterDrawer").hidden) drawer(false);
      else if (!el("contextMenu").hidden) closeMenu();
      else send("hide");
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
updateGridLayout();
render();
send("ready");
