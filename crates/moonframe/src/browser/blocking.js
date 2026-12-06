// The host's script for a web page with content blocking: a request its
// rules refused fails, and a page that sees that (an ad-blocker wall) takes
// it as a sign. For the hosts it refuses, where they are a third party to
// the page as the rules see it, a script, image or stylesheet that failed
// loads as empty, and a fetch that failed answers an empty 200; a load the
// rules let through (a listed site's own) fails as it would. A request that was not refused never fails here, so with blocking
// off nothing changes. It defeats simple walls, not a determined page: the
// replaced fetch, and which hosts answer empty, still show it is there.
(() => {
  const hosts = /*HOSTS*/ [];
  // `ads.example.` (the root's dot) is `ads.example` too.
  const hostOf = (url) => new URL(url, location.href).hostname.toLowerCase().replace(/\.$/, "");
  // A host's site, as near as the page can tell: its last two labels (an
  // address or a single label whole). The rules use the public suffix list;
  // this never takes a load they let through for a refused one, and may
  // take a refused one (on `co.uk`, `github.io`) for one they let through,
  // which then fails as it is.
  const site = (host) =>
    /^[0-9.]+$/.test(host) || host.includes(":") ? host : host.split(".").slice(-2).join(".");
  // The rules weigh a load against the top page, which a frame reads from
  // its ancestors' origins.
  const top = (() => {
    try {
      const ancestors = location.ancestorOrigins;
      const origin = ancestors && ancestors.length ? ancestors[ancestors.length - 1] : location.href;
      return site(hostOf(origin));
    } catch (_) {
      return "";
    }
  })();
  // Whether the rules refused a load of `url`: a listed host, a third
  // party to the top page.
  const listed = (url) => {
    try {
      const host = hostOf(url);
      const named = hosts.some((listed) => host === listed || host.endsWith("." + listed));
      return named && site(host) !== top;
    } catch (_) {
      return false;
    }
  };
  // Before the element's own listeners: a load error does not bubble, but
  // passes the window on its way down.
  window.addEventListener(
    "error",
    (event) => {
      const target = event.target;
      if (!target || target === window) return;
      const url = target.currentSrc || target.src || target.href || "";
      if (!url || !listed(url)) return;
      event.stopImmediatePropagation();
      event.preventDefault();
      target.dispatchEvent(new Event("load"));
    },
    true,
  );
  const fetched = window.fetch;
  if (typeof fetched === "function") {
    window.fetch = function (input) {
      const url = typeof input === "string" ? input : (input && input.url) || String(input);
      return fetched.apply(this, arguments).catch((error) => {
        if (listed(url)) return new Response("", { status: 200 });
        throw error;
      });
    };
  }
})();
