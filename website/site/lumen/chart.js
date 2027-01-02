// Keep the full comparisons readable in the HTML when scripts are disabled.
const metrics = [
  ["ms", "Startup plus 100 turns", 0],
  ["ms", "100 turns after startup", 0],
  ["ms", "Process tree CPU time including startup", 0],
  ["MiB", "Idle RAM after 100 turns, shared pages apportioned", 1],
  ["MiB", "Storage writes charged to the process tree by Linux", 2],
];

function setupComparison(comparison) {
  const controls = comparison.querySelector("fieldset");
  const choices = [...controls.querySelectorAll("input")];
  const tables = [...comparison.querySelectorAll("table")].map(table => {
    table.classList.add("chart");
    return [...table.tBodies[0].rows].map(row => ({
      row, values: [...row.cells].slice(1).map(cell => Number(cell.textContent)),
    }));
  });
  const note = comparison.querySelector(".note");

  function showMetric() {
    const index = choices.findIndex(choice => choice.checked);
    const [unit, description, digits] = metrics[index];
    // The two storage settings share a scale, even when one has zero writes.
    const max = Math.max(...tables.flatMap(rows => rows.map(({values}) => values[index]))) || 1;
    for (const row of comparison.querySelectorAll("tr")) {
      for (let i = 1; i < row.cells.length; i++) {
        row.cells[i].hidden = i !== index + 1;
      }
    }
    const format = new Intl.NumberFormat("en-US", {minimumFractionDigits: digits});
    for (const rows of tables) {
      const lowest = Math.min(...rows.map(({values}) => values[index]));
      const tied = rows.every(({values}) => values[index] === lowest);
      for (const {row, values} of rows) {
        const cell = row.cells[index + 1];
        const value = values[index];
        row.classList.toggle("lowest", !tied && value === lowest);
        cell.style.setProperty("--length", (100 * value / max) + "%");
        cell.textContent = format.format(value) + " " + unit;
      }
    }
    note.textContent = description + ".";
  }

  controls.addEventListener("change", showMetric);
  controls.hidden = false;
  showMetric();
}

document.querySelectorAll(".comparison").forEach(setupComparison);
