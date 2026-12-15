// Loaded into the existing WebView test after its initial catalog check.
(() => {
  const field = document.getElementById("searchInput");
  const grid = document.getElementById("searchGrid");
  const enter = (node) => node.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
  function input(query) {
    field.value = query;
    field.dispatchEvent(new Event("input", { bubbles: true }));
  }
  const results = (request, first, second) => window.workbenchEvent("results", {
    request,
    items: [{ id: second, score: 60 }, { id: first, score: 100 }],
  });
  // Repeat an earlier query and deliver both older replies before the current one.
  window.workbenchEvent("catalog", [
    { id: "user", name: "Terminal Tools", system: false },
    { id: "system", name: "Terminal", system: true },
  ]);
  const tab = document.getElementById("categoryTabs").firstElementChild;
  input("t");
  const firstRequest = request;
  results(firstRequest, "user", "system");
  input("te");
  const staleRequest = request;
  input("t");
  const currentRequest = request;
  enter(field);
  results(firstRequest, "user", "system");
  results(staleRequest, "user", "system");
  results(currentRequest, "system", "user");
  const first = grid.firstElementChild;
  const second = grid.lastElementChild;
  window.workbenchEvent("icons", [[1, "data:image/png;base64,iVBORw0KGgo="]]);
  second.focus();
  enter(second);
  field.focus();
  enter(field);
  window.ipc.postMessage(JSON.stringify({
    order: [...grid.children].map((card) => card.dataset.id),
    sameCard: first === grid.firstElementChild && !!first.querySelector("img"),
    sameTab: tab === document.getElementById("categoryTabs").firstElementChild,
  }));

  function key(node, key, options = {}) {
    node.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...options }));
  }
  input("");
  const apps = Array.from({ length: 5 }, (_, i) => ({ id: `a${i}`, name: `App ${i}`, system: false }));
  window.workbenchEvent("catalog", apps);
  input("app");
  window.workbenchEvent("results", { request, items: apps.map(({ id }) => ({ id, score: 100 })) });
  const cards = [...grid.children];
  // A three-column grid with two cards in its last row, independent of test viewport.
  cards.forEach((card, i) => {
    card.getBoundingClientRect = () => ({ top: Math.floor(i / 3) * 90, left: (i % 3) * 90 });
  });
  const selected = () => grid.querySelector('.selected[aria-pressed="true"]')?.dataset.id;
  const path = [selected()];
  function move(arrow) {
    key(document.activeElement, arrow);
    path.push(selected());
  }
  field.focus();
  move("ArrowDown"); // First result -> same column in last row.
  move("ArrowDown"); // Last row -> next card.
  move("ArrowDown"); // Last item stays selected.
  move("ArrowUp");   // Back to first row, same column.
  move("ArrowUp");   // First row -> previous card.
  move("ArrowUp");   // First item stays selected.
  move("ArrowRight");
  move("ArrowRight");
  move("ArrowDown"); // Short last row -> nearest column.
  key(document.activeElement, "Escape");
  const clearedFromGrid = field.value === "" && document.activeElement === field && grid.hidden;
  key(field, "Escape", { repeat: true });
  input("pending");
  const cancelled = request;
  enter(field);
  key(field, "Escape");
  results(cancelled, "a1", "a0");
  input("   ");
  key(field, "Escape");
  key(field, "Escape");
  window.ipc.postMessage(JSON.stringify({ path, clearedFromGrid, cleared: field.value === "" }));
  key(field, "i", { ctrlKey: true });
  key(field, "i", { ctrlKey: true, repeat: true });
  key(field, "I", { ctrlKey: true, shiftKey: true });
  key(field, "i", { ctrlKey: true, altKey: true });
  key(document.getElementById("openFilterDrawerBtn"), "i", { ctrlKey: true });
  window.ipc.postMessage(JSON.stringify({ shortcutsChecked: true }));

  window.workbenchOptions = { incremental: true, virtualThreshold: 100 };
  const many = Array.from({ length: 5000 }, (_, i) => ({ id: "v" + i, name: "Item " + i, system: false }));
  window.workbenchEvent("catalog", many);
  const browse = document.getElementById("userInstalledGrid");
  const original = browse.firstElementChild;
  window.workbenchEvent("preferences", { ...state.prefs, favorites: ["v0"] });
  const retained = original === browse.firstElementChild && !!original.querySelector(".favoriteMark");
  original.focus();
  key(original, "ArrowDown");
  const moved = document.activeElement.dataset.id === "v" + columns;
  field.focus();
  window.workbenchOptions.searchMs = 20;
  input("I");
  input("Item");
  enter(field);
  results(request, "v2", "v3");
  window.ipc.postMessage(JSON.stringify({ retained, moved, bounded: browse.children.length < 200 }));
})();
