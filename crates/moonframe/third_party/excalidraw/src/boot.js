// Runs before Excalidraw. Its fonts come as bytes in fonts.js, as the page
// may load none (`font-src 'none'`): each face it makes from an address gets
// those bytes in place of it. One without (the Chinese one, left out of the
// bundle) falls back to the system's.
(() => {
  if (window.origin !== "null") throw new Error("not in an opaque origin");
  const Face = window.FontFace;
  const bytes = (text) => Uint8Array.from(atob(text), (c) => c.charCodeAt(0));
  window.FontFace = function (family, source, descriptors) {
    const name = typeof source === "string" && /([\w-]+\.woff2)/.exec(source);
    const data = name && window.__moonframeFonts?.[name[1]];
    return new Face(family, data ? bytes(data).buffer : source, descriptors);
  };
  window.FontFace.prototype = Face.prototype;
})();
