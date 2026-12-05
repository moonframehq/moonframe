// The host's script for a web page with content blocking: a request its
// rules refused fails, and a page that sees that (an ad-blocker wall) takes
// it as a sign. For the hosts it refuses, a script, image or stylesheet
// that failed loads as empty, and a fetch that failed answers an empty
// 200. A request that was not refused never fails here, so with blocking
// off nothing changes. It defeats simple walls, not a determined page: the
// replaced fetch, and which hosts answer empty, still show it is there.
(() => {
  const hosts = /*HOSTS*/ [];
  const listed = (url) => {
    try {
      // `ads.example.` (the root's dot) is `ads.example` too.
      const host = new URL(url, location.href).hostname.toLowerCase().replace(/\.$/, "");
      return hosts.some((listed) => host === listed || host.endsWith("." + listed));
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
