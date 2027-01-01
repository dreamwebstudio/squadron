// Runs in every page of Squadron's own window on Windows. It adds the buttons that a window needs, and lets the empty
// parts of the top bar move it. See window.rs for the other side.
(() => {
  const host = window.chrome?.webview; if (!host || window.top !== window) return;
  const say = word => host.postMessage(word);
  // This runs before the page is there, so its first element is looked up each time and never kept
  const has = name => !!document.documentElement?.classList.contains(name);
  const icon = path => `<svg viewBox="0 0 16 16" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.4" aria-hidden="true"><path d="${path}"/></svg>`;
  const LARGE = "M3.500 3.500h9v9h-9z", BACK = "M5.500 5.500V3.500h7v7h-2M3.500 5.500h7v7h-7z";
  const build = () => {
    if (document.getElementById("own")) return;
    const root = document.documentElement, box = document.createElement("div"), style = document.createElement("style");
    style.textContent = `
      #own { position: fixed; z-index: 2147483647; top: 0; right: 0; display: flex; height: 60px; padding-right: 4px; color: #aab1bb; }
      #own button { display: grid; place-items: center; width: 42px; height: 60px; margin: 0; padding: 0; border: 0; border-radius: 0; background: none; color: inherit; cursor: default; }
      #own svg { box-sizing: content-box; padding: 11px; border-radius: 9px; transition: background .1s, color .1s; }
      #own button:hover svg { background: rgba(255, 255, 255, .1); color: #fff; } #own button:active svg { background: rgba(255, 255, 255, .16); }
      #own .shut:hover svg { background: #e5484d; color: #fff; } #own .shut:active svg { background: #c93b40; }
      #own button:focus-visible { outline: none; } #own button:focus-visible svg { outline: 2px solid #fff; outline-offset: -2px; }
      .own #head { padding-right: 146px !important; }
      @media (max-width: 640px) { #own, #own button { height: 54px; } #own button { width: 38px; } .own #head { padding-right: 126px !important; } }
      .rest #own { opacity: .55; }`;
    box.id = "own";
    box.innerHTML = `<button aria-label="Minimize" title="Minimize">${icon("M3.500 8h9")}</button><button aria-label="Maximize" title="Maximize">${icon(LARGE)}</button><button class="shut" aria-label="Close" title="Close">${icon("m4 4 8 8M12 4l-8 8")}</button>`;
    const [small, large, shut] = box.children;
    small.onclick = () => say("min"); large.onclick = () => say("max"); shut.onclick = () => say("close");
    // Next to the page, not in it: the page replaces everything inside itself when a newer window takes over.
    root.classList.add("own"); root.append(style, box);
    host.addEventListener("message", event => { const full = event.data === "full"; large.innerHTML = icon(full ? BACK : LARGE); large.title = full ? "Restore" : "Maximize"; large.setAttribute("aria-label", large.title); });
    addEventListener("blur", () => root.classList.add("rest")); addEventListener("focus", () => root.classList.remove("rest"));
    color(); addEventListener("theme", () => setTimeout(color)); say("ready");
  };
  // The strip that resizes the window at the top takes the color of what is below it
  let told = "";
  function color() {
    const bar = document.getElementById("head"), shown = bar && getComputedStyle(bar).visibility !== "hidden", canvas = document.createElement("canvas"), c = canvas.getContext("2d", { willReadFrequently: true });
    c.fillStyle = getComputedStyle(shown ? bar : document.body || document.documentElement).backgroundColor; c.fillRect(0, 0, 1, 1);
    const hex = [...c.getImageData(0, 0, 1, 1).data].slice(0, 3).map(n => n.toString(16).padStart(2, "0")).join("");
    if (hex !== told) { told = hex; say("color " + hex); }
  }
  // The whole top bar moves the window. Its buttons do too, once they are pulled and not just pressed: a small window has
  // little else there. Pages without a bar move at their upper edge.
  const holds = (event, buttons) => {
    if (!event.target.closest || event.target.closest("input, select, textarea, dialog, [role=dialog], #own, #plan") || !buttons && event.target.closest("button, a")) return false;
    return event.target.closest?.("#head, #brand") || (event.clientY < 48 && !document.querySelector("#head:not(.wizard #head)"));
  };
  let from = null, pulled = false;
  addEventListener("pointerdown", event => { pulled = false; const far = event.button ? 0 : holds(event) ? 3 : holds(event, true) ? 6 : 0; from = far ? [event.clientX, event.clientY, far] : null; }, true);
  addEventListener("pointermove", event => { if (!event.buttons) pulled = false; if (from && event.buttons & 1 && Math.hypot(event.clientX - from[0], event.clientY - from[1]) > from[2]) { from = null; pulled = true; say("drag"); } }, true);
  // A button that the window was pulled by is not pressed as well when it is let go
  addEventListener("click", event => { if (pulled) { pulled = false; event.preventDefault(); event.stopImmediatePropagation(); } }, true);
  addEventListener("pointerup", () => from = null, true);
  addEventListener("keydown", () => pulled = false, true);
  // Pulling the bar selects no text, and never drags text that was selected already in place of the window
  for (const type of ["selectstart", "dragstart"]) addEventListener(type, event => { if (from || pulled) event.preventDefault(); }, true);
  addEventListener("dblclick", event => { if (holds(event)) say("max"); }, true);
  addEventListener("contextmenu", event => { if (holds(event)) say("menu"); }, true);
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", build); else build();
})();
