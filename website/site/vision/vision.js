// moonframe.dev/vision/ — Interactive examples and chapter rail highlight.
(function () {
  // 1. Pillar I — Change the app without losing your work
  const m1Steps = [
    {
      min: "hides under 240 px",
      showSz: false,
      open: false,
      pickedNotes: false,
      note:
        'You ask: "Why did file sizes disappear?"\n\n' +
        'Answer: This sidebar is 239 px wide.\n' +
        'explorer/main.luau (line 378) hides sizes below 240 px.',
      st: "Step 1 · Asked why sizes were hidden (nothing changed yet)."
    },
    {
      min: "shows at 220 px+",
      showSz: true,
      open: false,
      pickedNotes: false,
      note:
        'Preview: lower the cutoff from 240 px to 220 px.\n\n' +
        'You check the preview and approve it.\n' +
        'File sizes appear right away — no restart.',
      st: "Step 2 · Approved the new layout; file sizes now show at 239 px."
    },
    {
      min: "shows at 220 px+",
      showSz: true,
      open: true,
      pickedNotes: true,
      note:
        'You keep working:\n' +
        '• Opened docs/ and tests/\n' +
        '• Selected docs/notes.txt\n' +
        '• Cursor stayed in the filter box',
      st: "Step 3 · Opened two folders and kept working."
    },
    {
      min: "back to 240 px",
      showSz: false,
      open: true,
      pickedNotes: true,
      note:
        'You change your mind and undo the layout edit.\n\n' +
        '• File sizes hide again (original file restored)\n' +
        '• docs/ and tests/ stay open\n' +
        '• docs/notes.txt stays selected',
      st: "Step 4 · Undid the layout change — your work stayed untouched."
    }
  ];

  const m1Btns = document.querySelectorAll(".sim-btn");
  function setM1(index) {
    const s = m1Steps[index];
    document.getElementById("m1-rule").textContent = s.min;
    document.getElementById("m1-out").textContent = s.note;
    document.getElementById("m1-st").textContent = s.st;
    document.querySelectorAll(".sim-row .sz").forEach(function (el) {
      el.classList.toggle("hidden", !s.showSz);
    });
    document.getElementById("m1-notes").style.display = s.open ? "flex" : "none";
    document.getElementById("m1-spec").style.display = s.open ? "flex" : "none";
    document.getElementById("m1-notes").classList.toggle("selected-after", s.pickedNotes);
    m1Btns.forEach(function (btn, idx) {
      btn.setAttribute("aria-pressed", String(idx === index));
    });
  }
  m1Btns.forEach(function (btn) {
    btn.addEventListener("click", function () {
      setM1(Number(btn.dataset.step));
    });
  });

  // 2. Pillar II — Shared playback controls across windows
  let lrPlaying = true;
  let lrPos = 34;
  let lrSelected = "Pacific.wav";

  function formatTime(pct) {
    const sec = Math.round((pct / 100) * 16);
    return "0:" + (sec < 10 ? "0" + sec : String(sec));
  }

  function syncLR() {
    document.querySelectorAll("[data-lr-toggle]").forEach(function (btn) {
      btn.textContent = lrPlaying ? "Pause" : "Play";
    });
    ["a", "b"].forEach(function (key) {
      const badge = document.getElementById("lr-state-" + key);
      badge.textContent = (lrPlaying ? "Playing · " : "Paused · ") + formatTime(lrPos);
      badge.classList.toggle("paused", !lrPlaying);
      document.getElementById("lr-bar-" + key).style.width = lrPos + "%";
    });
  }

  document.querySelectorAll(".lr-file").forEach(function (btn) {
    btn.addEventListener("click", function () {
      lrSelected = btn.dataset.file;
      document.querySelectorAll(".lr-file").forEach(function (other) {
        other.setAttribute("aria-pressed", String(other === btn));
      });
    });
  });

  document.getElementById("lr-play-sel").addEventListener("click", function () {
    ["a", "b"].forEach(function (key) {
      document.getElementById("lr-track-" + key).textContent = lrSelected;
    });
    lrPlaying = true;
    lrPos = 10;
    syncLR();
  });

  document.querySelectorAll("[data-lr-toggle]").forEach(function (btn) {
    btn.addEventListener("click", function () {
      lrPlaying = !lrPlaying;
      syncLR();
    });
  });

  document.querySelectorAll("[data-lr-seek-to]").forEach(function (btn) {
    btn.addEventListener("click", function () {
      lrPos = Number(btn.dataset.lrSeekTo);
      syncLR();
    });
  });

  document.querySelectorAll("[data-lr-seek]").forEach(function (track) {
    track.addEventListener("click", function (e) {
      const rect = track.getBoundingClientRect();
      lrPos = Math.max(4, Math.min(96, Math.round(((e.clientX - rect.left) / rect.width) * 100)));
      syncLR();
    });
  });

  // 3. Pillar III — Meridian draggable pull-down screen
  const waveEl = document.getElementById("m-wave");
  const mStudioTime = document.getElementById("m-studio-time");
  const waveHeights = [18, 32, 48, 26, 42, 52, 30, 14, 22, 40, 46, 35, 20, 38, 48, 28, 16, 34, 44, 24];
  let waveIndex = 7;

  const waveButtons = waveHeights.map(function (h, idx) {
    const bar = document.createElement("button");
    const sec = Math.round((idx / (waveHeights.length - 1)) * 16);
    bar.type = "button";
    bar.style.height = h + "px";
    bar.tabIndex = -1;
    bar.setAttribute("aria-label", "Seek studio recording to " + sec + " seconds");
    bar.addEventListener("click", function () {
      waveIndex = idx;
      updateWave();
      mStudioTime.textContent = "0:" + (sec < 10 ? "0" + sec : String(sec)) + " / 0:16";
    });
    waveEl.appendChild(bar);
    return bar;
  });

  function updateWave() {
    waveButtons.forEach(function (bar, idx) {
      bar.classList.toggle("past", idx <= waveIndex);
      bar.setAttribute("aria-pressed", String(idx === waveIndex));
    });
  }
  updateWave();

  const mFront = document.getElementById("m-front");
  const mStage = document.getElementById("m-stage");
  const mBack = mStage.querySelector(".m-back");
  const mGrip = document.getElementById("m-grip");
  const mPct = document.getElementById("m-pct");
  const mTopBtn = document.getElementById("m-top");
  const mSplitBtn = document.getElementById("m-split");
  const mStudioBtn = document.getElementById("m-studio");

  let mOffset = 0;
  let dragging = false;
  let dragStartY = 0;
  let dragStartOff = 0;

  function setMeridian(pct) {
    mOffset = Math.max(0, Math.min(86, pct));
    mFront.style.transform = "translateY(" + mOffset + "%)";
    mPct.textContent = Math.round(mOffset) + "% pulled down";
    mTopBtn.setAttribute("aria-pressed", String(mOffset < 12));
    mSplitBtn.setAttribute("aria-pressed", String(mOffset >= 35 && mOffset <= 60));
    mStudioBtn.setAttribute("aria-pressed", String(mOffset > 70));

    const rearVisible = mOffset >= 35;
    if (mBack) {
      mBack.inert = !rearVisible;
      mBack.setAttribute("aria-hidden", String(!rearVisible));
      if (!rearVisible && mBack.contains(document.activeElement)) {
        document.activeElement.blur();
      }
    }
    waveButtons.forEach(function (bar) {
      bar.tabIndex = rearVisible ? 0 : -1;
    });
  }
  setMeridian(0);

  mTopBtn.addEventListener("click", function () { setMeridian(0); });
  mSplitBtn.addEventListener("click", function () { setMeridian(47); });
  mStudioBtn.addEventListener("click", function () { setMeridian(84); });

  mGrip.addEventListener("pointerdown", function (e) {
    dragging = true;
    dragStartY = e.clientY;
    dragStartOff = mOffset;
    mFront.classList.add("dragging");
    mGrip.setPointerCapture(e.pointerId);
  });
  mGrip.addEventListener("pointermove", function (e) {
    if (!dragging) return;
    const dy = ((e.clientY - dragStartY) / mStage.clientHeight) * 100;
    setMeridian(dragStartOff + dy);
  });
  mGrip.addEventListener("pointerup", function () {
    if (!dragging) return;
    dragging = false;
    mFront.classList.remove("dragging");
  });
  mGrip.addEventListener("pointercancel", function () {
    dragging = false;
    mFront.classList.remove("dragging");
  });
  document.addEventListener("keydown", function (e) {
    if (e.key === "Escape" && dragging) {
      dragging = false;
      mFront.classList.remove("dragging");
      setMeridian(dragStartOff);
    }
  });

  // 4. Sticky chapter rail active state
  const railLinks = Array.from(document.querySelectorAll(".rail ol a"));
  const sections = railLinks
    .map(function (a) { return document.querySelector(a.getAttribute("href")); })
    .filter(Boolean);

  if ("IntersectionObserver" in window && sections.length) {
    const observer = new IntersectionObserver(function (entries) {
      entries.forEach(function (entry) {
        if (!entry.isIntersecting) return;
        const id = "#" + entry.target.id;
        railLinks.forEach(function (a) {
          a.classList.toggle("on", a.getAttribute("href") === id);
        });
      });
    }, { rootMargin: "-20% 0px -65% 0px" });
    sections.forEach(function (s) { observer.observe(s); });
  }
})();
