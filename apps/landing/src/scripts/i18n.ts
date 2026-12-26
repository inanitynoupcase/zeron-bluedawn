import {
  MESSAGES,
  htmlLang,
  isLocale,
  localePath,
  lookupMessage,
  resolveInitialLocale,
  type Locale,
} from "../i18n/messages.ts";

const STORAGE_KEY = "zeron-lang";
const reduceMotion = () => window.matchMedia("(prefers-reduced-motion: reduce)").matches;

function readStoredLocale(): string | null {
  try {
    return localStorage.getItem(STORAGE_KEY);
  } catch {
    return null;
  }
}

function writeStoredLocale(locale: Locale): void {
  try {
    localStorage.setItem(STORAGE_KEY, locale);
  } catch {}
}

let activeLocale: Locale = isLocale(document.documentElement.dataset.locale)
  ? document.documentElement.dataset.locale
  : "en";
let swapTimer: number | undefined;
let swapFrame: number | undefined;

export function getCurrentLocale(): Locale {
  return activeLocale;
}

function updateDomStrings(locale: Locale): void {
  const t = MESSAGES[locale];
  const is404 = document.documentElement.dataset.page === "404";

  document.documentElement.lang = htmlLang(locale);
  document.documentElement.dataset.locale = locale;
  document.title = is404 ? t.notFound.pageTitle : t.site.title;

  const descMeta = document.querySelector<HTMLMetaElement>('meta[name="description"]');
  if (descMeta) descMeta.content = t.site.description;
  const ogTitle = document.querySelector<HTMLMetaElement>('meta[property="og:title"]');
  if (ogTitle) ogTitle.content = document.title;
  const ogDesc = document.querySelector<HTMLMetaElement>('meta[property="og:description"]');
  if (ogDesc) ogDesc.content = t.site.description;

  const checksumList = document.querySelector<HTMLElement>("[data-checksums]");
  const checksumsLoaded = checksumList?.dataset.checksumsLoaded === "true";

  for (const el of document.querySelectorAll<HTMLElement>("[data-i18n]")) {
    const key = el.dataset.i18n;
    if (!key) continue;
    const value = lookupMessage(locale, key);
    if (value !== undefined) el.textContent = value;
  }

  for (const el of document.querySelectorAll<HTMLElement>("[data-i18n-html]")) {
    if (checksumsLoaded && el.hasAttribute("data-checksum-fallback")) continue;
    const key = el.dataset.i18nHtml;
    if (!key) continue;
    const value = lookupMessage(locale, key);
    if (value !== undefined) el.innerHTML = value;
  }

  for (const el of document.querySelectorAll<HTMLElement>("[data-i18n-aria]")) {
    const key = el.dataset.i18nAria;
    if (!key) continue;
    const value = lookupMessage(locale, key);
    if (value !== undefined) el.setAttribute("aria-label", value);
  }

  const targetHome = localePath(locale);
  for (const link of document.querySelectorAll<HTMLAnchorElement>("[data-home-link]")) {
    link.href = targetHome;
  }
  for (const link of document.querySelectorAll<HTMLAnchorElement>("[data-changes-link]")) {
    link.href = is404 ? `${targetHome}#changes` : "#changes";
  }

  const releaseUrl = document.querySelector<HTMLAnchorElement>("[data-release-notes]")?.href;
  if (releaseUrl && !checksumsLoaded && checksumList) {
    for (const a of checksumList.querySelectorAll<HTMLAnchorElement>("[data-release-notes]")) {
      a.href = releaseUrl;
    }
  }

  window.dispatchEvent(new CustomEvent("zeron:localechange", { detail: { locale } }));
}

function measureAndPlaceLine(switcher: HTMLElement, instant: boolean): void {
  const line = switcher.querySelector<HTMLElement>(".lang-line");
  const selected = switcher.querySelector<HTMLButtonElement>('.lang-btn[aria-checked="true"]');
  if (!line || !selected) return;

  const box = switcher.getBoundingClientRect();
  if (box.width === 0) return;
  const scale = switcher.offsetWidth > 0 ? box.width / switcher.offsetWidth : 1;
  const btnBox = selected.getBoundingClientRect();
  const x = (btnBox.left - box.left) / scale;
  const w = btnBox.width / scale;
  const transform = `translateX(${x}px) scaleX(${w})`;

  if (instant) {
    line.style.transition = "none";
    line.style.transform = transform;
    void line.offsetWidth;
    line.style.transition = "";
  } else {
    line.style.transform = transform;
  }
}

function syncSwitchers(locale: Locale, instantLine: boolean): void {
  for (const switcher of document.querySelectorAll<HTMLElement>("[data-lang-switcher]")) {
    for (const btn of switcher.querySelectorAll<HTMLButtonElement>(".lang-btn")) {
      const on = btn.dataset.lang === locale;
      btn.setAttribute("aria-checked", String(on));
      btn.tabIndex = on ? 0 : -1;
    }
    measureAndPlaceLine(switcher, instantLine);
  }
}

function applyLocale(
  locale: Locale,
  opts: { animate: boolean; instantLine: boolean; persist: boolean; syncUrl: boolean },
): void {
  if (swapTimer !== undefined) {
    window.clearTimeout(swapTimer);
    swapTimer = undefined;
  }
  if (swapFrame !== undefined) {
    window.cancelAnimationFrame(swapFrame);
    swapFrame = undefined;
  }

  activeLocale = locale;
  syncSwitchers(locale, opts.instantLine);
  if (opts.persist) writeStoredLocale(locale);

  if (opts.syncUrl && document.documentElement.dataset.page === "home") {
    const nextUrl = `${localePath(locale)}${window.location.hash}`;
    const currentUrl = `${window.location.pathname}${window.location.hash}`;
    if (nextUrl !== currentUrl) {
      window.history.replaceState(null, "", nextUrl);
    }
  }

  if (opts.animate && !reduceMotion()) {
    document.documentElement.dataset.i18nSwitching = "true";
    swapTimer = window.setTimeout(() => {
      swapTimer = undefined;
      updateDomStrings(locale);
      swapFrame = window.requestAnimationFrame(() => {
        swapFrame = undefined;
        delete document.documentElement.dataset.i18nSwitching;
      });
    }, 60);
  } else {
    delete document.documentElement.dataset.i18nSwitching;
    updateDomStrings(locale);
  }
}

function initSwitchers(): void {
  const switchers = [...document.querySelectorAll<HTMLElement>("[data-lang-switcher]")];
  if (switchers.length === 0) return;

  for (const switcher of switchers) {
    const buttons = [...switcher.querySelectorAll<HTMLButtonElement>(".lang-btn")];
    const line = switcher.querySelector<HTMLElement>(".lang-line");

    for (const [index, btn] of buttons.entries()) {
      btn.addEventListener("click", () => {
        const next = btn.dataset.lang;
        if (!isLocale(next) || next === activeLocale) return;
        applyLocale(next, { animate: true, instantLine: false, persist: true, syncUrl: true });
      });

      btn.addEventListener("keydown", (event) => {
        let nextIndex = -1;
        if (event.key === "ArrowRight") nextIndex = (index + 1) % buttons.length;
        else if (event.key === "ArrowLeft") nextIndex = (index - 1 + buttons.length) % buttons.length;
        else if (event.key === "Home") nextIndex = 0;
        else if (event.key === "End") nextIndex = buttons.length - 1;
        if (nextIndex < 0) return;
        event.preventDefault();
        const target = buttons[nextIndex]!;
        target.focus({ preventScroll: true });
        const next = target.dataset.lang;
        if (isLocale(next) && next !== activeLocale) {
          applyLocale(next, { animate: false, instantLine: true, persist: true, syncUrl: true });
        }
      });
    }

    measureAndPlaceLine(switcher, true);
    switcher.dataset.ready = "true";

    if (typeof ResizeObserver !== "undefined") {
      const ro = new ResizeObserver(() => {
        const moving = (line?.getAnimations().length ?? 0) > 0;
        measureAndPlaceLine(switcher, !moving);
      });
      ro.observe(switcher);
      for (const btn of buttons) ro.observe(btn);
    }
  }

  document.fonts?.ready.then(() => {
    for (const switcher of switchers) {
      const line = switcher.querySelector<HTMLElement>(".lang-line");
      const moving = (line?.getAnimations().length ?? 0) > 0;
      measureAndPlaceLine(switcher, !moving);
    }
  });
}

const initialLocale = resolveInitialLocale({
  pathname: window.location.pathname,
  search: window.location.search,
  stored: readStoredLocale(),
  languages: navigator.languages?.length ? navigator.languages : [navigator.language],
});

if (initialLocale !== activeLocale) {
  activeLocale = initialLocale;
  updateDomStrings(initialLocale);
  syncSwitchers(initialLocale, true);
}

initSwitchers();
