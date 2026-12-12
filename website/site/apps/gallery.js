// Each caption is a full-size link. Enhance the plate in place and share
// its selection with the larger view, including when the dialog closes.
{
  const dialog = document.querySelector("dialog");
  const frame = document.querySelector(".frame");
  const links = [...document.querySelectorAll("figcaption a")];
  const media = dialog.querySelector(".media");
  const steps = dialog.querySelector(".steps");
  let current = links.findIndex(link => link.hasAttribute("aria-current"));

  function select(index) {
    links[current].removeAttribute("aria-current");
    current = (index + links.length) % links.length;
    const link = links[current];
    link.setAttribute("aria-current", "true");
    frame.href = link.href;
    frame.firstElementChild.alt = link.dataset.alt;
    frame.firstElementChild.src = link.href;
    document.querySelector("figcaption .label").textContent = "Fig. " + String(current + 1).padStart(2, "0");
    steps.querySelector("span").textContent = link.textContent + " · " + (current + 1) + " / " + links.length;
    if (dialog.open) media.replaceChildren(frame.firstElementChild.cloneNode());
  }

  function enhance(link, action) {
    link?.addEventListener("click", event => {
      if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
      event.preventDefault();
      action();
    });
  }

  function show(index) {
    steps.hidden = false;
    dialog.showModal();
    select(index);
  }

  links.forEach((link, index) => enhance(link, () => select(index)));
  enhance(frame, () => show(current));
  enhance(document.querySelector("#tour"), () => show(0));
  const watch = document.querySelector("#watch");
  enhance(watch, () => {
    const video = document.createElement("video");
    video.controls = true;
    video.playsInline = true;
    video.src = watch.href;
    steps.hidden = true;
    media.replaceChildren(video);
    dialog.showModal();
    video.play().catch(() => video.focus());
  });

  dialog.querySelector(".previous").onclick = () => select(current - 1);
  dialog.querySelector(".next").onclick = () => select(current + 1);
  dialog.querySelector(".close").onclick = () => dialog.close();
  dialog.onkeydown = event => {
    if (steps.hidden) return;
    if (event.key === "ArrowLeft") select(current - 1);
    if (event.key === "ArrowRight") select(current + 1);
  };
  dialog.onclick = event => { if (event.target === dialog) dialog.close(); };
  dialog.onclose = () => media.replaceChildren();
}
