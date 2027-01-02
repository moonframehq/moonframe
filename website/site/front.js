// The two silent illustrations run once, in order. A visitor can take over
// either player at any point, including when autoplay is unavailable.
(() => {
  const simple = document.querySelector("#simple video");
  const lumen = document.querySelector("#lumen video");
  const players = [simple, lumen];
  const motion = matchMedia("(prefers-reduced-motion: reduce)");
  const visible = new Set();
  const allowSequence = () => !motion.matches && !navigator.connection?.saveData;
  let automatic = allowSequence();
  let selected = null;
  let flight = null;
  let handedOff = false;

  function control(video, playing) {
    const button = video.nextElementSibling;
    const action = playing ? "Pause" : video.ended ? "Replay" : "Play";
    button.classList.toggle("playing", playing);
    button.setAttribute("aria-label", action + (video === simple ? " Simple" : " Lumen") + " demo");
  }

  function play(video) {
    if (!video.paused || video.error) return;
    video.play().catch(error => {
      if (error.name === "AbortError") return; // Paused before the first frame.
      if (selected && selected !== video) return;
      automatic = false;
      selected = null;
      control(video, false);
    });
  }

  function sync() {
    if (flight) {
      if (!document.hidden && players.every(video => visible.has(video))) return;
      flight.cancel();
    }
    const next = automatic
      ? players.find(video => visible.has(video) && !video.ended && !video.error)
      : selected;
    for (const video of players) {
      if (document.hidden || !visible.has(video) || next !== video) video.pause();
      else play(video);
    }
  }

  const observer = new IntersectionObserver(entries => {
    for (const entry of entries) {
      if (entry.intersectionRatio >= .5) visible.add(entry.target);
      else visible.delete(entry.target);
    }
    sync();
  }, {threshold: .5});

  for (const video of players) {
    const button = video.nextElementSibling;
    video.controls = false;
    button.hidden = false;
    button.onclick = () => {
      const pause = !video.paused || (flight && video === simple);
      flight?.cancel();
      automatic = !pause && !video.ended && video === simple && allowSequence() && lumen.currentTime === 0;
      selected = pause || automatic ? null : video;
      sync();
    };
    video.onplay = () => control(video, true);
    video.onpause = () => control(video, video === simple && !!flight);
    video.onended = () => {
      if (selected === video) selected = null;
      control(video, false);
      sync();
    };
    video.onerror = () => {
      button.hidden = true;
      sync();
    };
    observer.observe(video);
  }
  document.addEventListener("visibilitychange", sync);
  motion.onchange = () => {
    if (!motion.matches) return;
    selected = null;
    automatic = false;
    flight?.cancel();
    sync();
  };

  // Near the gallery scene, prepare Lumen's first frame. Slow connections
  // can skip the transition without holding up either illustration.
  simple.ontimeupdate = () => {
    if (!automatic || handedOff || !visible.has(lumen) || lumen.currentTime > 0) return;
    if (simple.currentTime < 20 || !Element.prototype.animate) return;
    if (lumen.preload !== "auto") lumen.preload = "auto";
    if (simple.currentTime < 25.58) return;
    handedOff = true;
    if (simple.currentTime > 26.4 || lumen.readyState < 2 || simple.paused) return;
    flight = passGame();
  };

  function passGame() {
    const from = simple.getBoundingClientRect();
    const to = lumen.getBoundingClientRect();
    const stacked = to.top > from.bottom;
    // Don't fly the game to a point below the screen.
    if (to.top + to.height / 2 > innerHeight || from.top + from.height * .19 < 0) return;

    // Crop Star Hop out of the two 1200 × 650 films. Capture each once,
    // then let the compositor move the tile and wipe between the frames.
    const tile = document.createElement("div");
    tile.className = "handoff";
    tile.setAttribute("aria-hidden", "true");
    const crop = (video, x, y, w, h) => {
      const canvas = document.createElement("canvas");
      canvas.width = w;
      canvas.height = h;
      canvas.getContext("2d").drawImage(video, x, y, w, h, 0, 0, w, h);
      tile.append(canvas);
      return canvas;
    };
    crop(simple, 797, 31, 377, 188);
    const game = crop(lumen, 22, 110, 1156, 415);
    document.body.append(tile);
    simple.pause();
    const timing = {duration: 1360, easing: "ease-in-out", fill: "both"};
    const startX = from.left + from.width * .821;
    const startY = from.top + from.height * .19;
    const endX = to.left + to.width / 2;
    const endY = to.top + to.height * 317.5 / 650;
    const frames = Array.from({length: 21}, (_, i) => {
      const t = i / 20, arc = Math.sin(t * Math.PI);
      const x = startX + (endX - startX) * t - (stacked ? from.width * .06 * arc : 0);
      const y = startY + (endY - startY) * t + (stacked ? 0 : 25 * arc);
      const growth = stacked ? .05 : .19;
      const width = from.width * (.314 * (1 - t) + growth * arc) + to.width * 1156 / 1200 * t;
      const height = width * (.5 + (415 / 1156 - .5) * t);
      const angle = arc * (stacked ? 6 : -7);
      return {transform: `translate(${x}px, ${y}px) rotate(${angle}deg) scale(${width / 500}, ${height / 200})`};
    });
    const move = tile.animate(frames, timing);
    game.animate([{clipPath: "inset(0 100% 0 0)"}, {clipPath: "inset(0)"}],
      {...timing, delay: 420, duration: 330});
    const fade = lumen.animate([{opacity: 1}, {opacity: 0}], {...timing, duration: 680});
    const cancel = () => {
      flight?.cancel();
      sync();
    };
    addEventListener("scroll", cancel);
    addEventListener("resize", cancel);
    function cleanup() {
      removeEventListener("scroll", cancel);
      removeEventListener("resize", cancel);
      tile.remove();
      fade.cancel();
      flight = null;
      control(simple, false);
    }
    move.onfinish = () => {
      cleanup();
      // Let Simple fold its gallery away while Lumen replays the missed coin.
      play(simple);
      play(lumen);
    };
    return {cancel() { move.cancel(); cleanup(); }};
  }
})();
