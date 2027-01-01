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
  const rows = [...comparison.querySelectorAll("tbody tr")];
  const values = rows.map(row => [...row.cells].slice(1).map(cell => Number(cell.textContent)));
  const note = comparison.querySelector(".note");

  function showMetric() {
    const index = choices.findIndex(choice => choice.checked);
    const [unit, description, digits] = metrics[index];
    // The two storage settings share a scale, even when one has zero writes.
    const max = Math.max(...values.map(row => row[index])) || 1;
    for (const row of comparison.querySelectorAll("tr")) {
      for (let i = 1; i < row.cells.length; i++) {
        row.cells[i].hidden = i !== index + 1;
      }
    }
    rows.forEach((row, i) => {
      const cell = row.cells[index + 1];
      const value = values[i][index];
      cell.style.setProperty("--length", (100 * value / max) + "%");
      cell.textContent = value.toLocaleString("en-US", {minimumFractionDigits: digits}) + " " + unit;
    });
    note.textContent = description + ".";
  }

  controls.addEventListener("change", showMetric);
  controls.hidden = false;
  for (const table of comparison.querySelectorAll("table")) table.classList.add("chart");
  showMetric();
}

document.querySelectorAll(".comparison").forEach(setupComparison);
