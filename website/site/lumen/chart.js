// Keep the full comparisons readable in the HTML when scripts are disabled.
const metrics = {
  total: ["ms", "Startup plus 100 turns", 0],
  turns: ["ms", "100 turns after startup", 0],
  cpu: ["ms", "Process tree CPU time including startup", 0],
  memory: ["MiB", "Idle RAM after 100 turns, shared pages apportioned", 1],
  writes: ["MiB", "Storage writes charged to the process tree by Linux", 2],
  payload: ["MiB", "Request bodies sent over 100 turns, including history and tool definitions", 2],
};

const reducedMotion = matchMedia("(prefers-reduced-motion: reduce)");

function setupComparison(comparison) {
  const controls = comparison.querySelector("fieldset");
  const choices = [...controls.querySelectorAll("input")];
  const tables = [...comparison.querySelectorAll("table")].map(table => {
    table.classList.add("chart");
    const body = table.tBodies[0];
    const entries = [...body.rows].map(row => ({
      row, values: [...row.cells].slice(1).map(cell => Number(cell.textContent)),
    }));
    return {body, entries};
  });
  const all = tables.flatMap(table => table.entries);
  const note = comparison.querySelector(".note");

  function showMetric(animate) {
    const index = choices.findIndex(choice => choice.checked);
    const [unit, description, digits] = metrics[choices[index].value];
    const format = new Intl.NumberFormat("en-US", {minimumFractionDigits: digits});
    // The two storage settings share a scale, even when one has zero writes.
    const max = Math.max(...all.map(entry => entry.values[index])) || 1;
    // Capture in-flight positions before cancelling a previous switch.
    const tops = animate && !reducedMotion.matches && Element.prototype.animate
      ? all.map(({row}) => row.getBoundingClientRect().top) : null;
    if (animate) {
      for (const {row} of all) row.getAnimations?.().forEach(motion => motion.cancel());
    }

    for (const row of comparison.querySelectorAll("tr")) {
      for (let i = 1; i < row.cells.length; i++) {
        row.cells[i].hidden = i !== index + 1;
      }
    }
    for (const {body, entries} of tables) {
      // Stable sort keeps tied rows in their current order.
      entries.sort((a, b) => a.values[index] - b.values[index]);
      const lowest = entries[0].values[index];
      const tied = entries.at(-1).values[index] === lowest;
      entries.forEach(({row, values}, rank) => {
        if (body.rows[rank] !== row) body.insertBefore(row, body.rows[rank]);
        const cell = row.cells[index + 1];
        const value = values[index];
        row.classList.toggle("lowest", !tied && value === lowest);
        cell.style.setProperty("--length", (100 * value / max) + "%");
        cell.textContent = format.format(value) + " " + unit;
      });
    }
    note.textContent = description + ".";
    if (!tops) return;

    // Read the new layout once, then let the browser animate only the moves.
    const offsets = all.map(({row}, i) => tops[i] - row.getBoundingClientRect().top);
    all.forEach(({row}, i) => {
      if (!offsets[i]) return;
      row.animate(
        [{transform: `translateY(${offsets[i]}px)`}, {transform: "translateY(0)"}],
        {duration: 320, easing: "cubic-bezier(.22,.8,.25,1)"}
      );
    });
  }

  controls.addEventListener("change", () => showMetric(true));
  controls.hidden = false;
  showMetric(false);
}

document.querySelectorAll(".comparison").forEach(setupComparison);
