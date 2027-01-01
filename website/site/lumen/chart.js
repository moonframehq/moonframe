// Keep the full comparison readable in the HTML when scripts are disabled.
const comparison = document.querySelector(".comparison");
const controls = comparison.querySelector("fieldset");
const choices = [...controls.querySelectorAll("input")];
const table = comparison.querySelector("table");
const rows = [...table.tBodies[0].rows];
const metrics = [
  ["ms", "Startup plus 100 turns"],
  ["ms", "100 turns after startup"],
  ["ms", "Process tree CPU time including startup"],
  ["MiB", "Idle RAM after 100 turns, shared pages apportioned"],
];

function showMetric() {
  const index = choices.findIndex(choice => choice.checked);
  const [unit, description] = metrics[index];
  const values = rows.map(row => Number(row.cells[index + 1].dataset.value));
  const max = Math.max(...values);
  for (const row of table.rows) {
    for (let i = 1; i < row.cells.length; i++) {
      row.cells[i].hidden = i !== index + 1;
    }
  }
  rows.forEach((row, i) => {
    const cell = row.cells[index + 1];
    cell.style.setProperty("--length", (100 * values[i] / max) + "%");
    cell.textContent = values[i].toLocaleString("en-US", {minimumFractionDigits: unit === "MiB" ? 1 : 0}) + " " + unit;
  });
  comparison.querySelector(".note").textContent = description + ".";
}

for (const row of rows) {
  for (const cell of row.querySelectorAll("td")) cell.dataset.value = cell.textContent;
}
controls.addEventListener("change", showMetric);
controls.hidden = false;
table.classList.add("chart");
showMetric();
