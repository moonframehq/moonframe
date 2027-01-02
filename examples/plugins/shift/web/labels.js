"use strict";

// A live update must leave the focused chat in the keyboard tab order.
function updateLabels(container, stations, select) {
  const buttons = new Map(Array.from(container.children, (button) => [button.dataset.chat, button]));
  for (const [index, station] of stations.entries()) {
    let button = buttons.get(station.id);
    if (!button) {
      button = document.createElement("button");
      button.dataset.chat = station.id;
      button.append(document.createElement("small"), document.createTextNode(""));
    }
    buttons.delete(station.id);
    station.button = button;
    button.onclick = () => select(station);
    if (button.title !== station.title) {
      button.title = station.title;
      button.lastChild.data = station.title;
    }
    if (button.firstChild.textContent !== station.status) {
      button.firstChild.textContent = station.status;
      button.style.setProperty("--light", station.light);
    }

    const next = container.children[index] ?? null;
    if (next === button) continue;
    if (button === document.activeElement) {
      // Move preceding siblings past the focused button without detaching it.
      const following = button.nextSibling;
      while (container.children[index] !== button) {
        container.insertBefore(container.children[index], following);
      }
    } else {
      container.insertBefore(button, next);
    }
  }
  for (const stale of buttons.values()) stale.remove();
}
