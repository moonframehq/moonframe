// Keep all measurements in the static table when scripting is unavailable.
const table = document.querySelector("#typing");
const picker = document.querySelector(".comparison fieldset");
const body = table.tBodies[0];
const rows = Array.from(body.rows);
const descriptions = [
  "Median time from a keystroke to the app writing the character back.",
  "95% of keystrokes came back within the time shown.",
  "Median time from launch until the app returned the first typed character.",
  "Median resident memory of the app and its child processes after typing."
];

function compare() {
  const column = Number(picker.querySelector(":checked").value);
  const value = row => Number(row.cells[column].textContent);
  rows.sort((a, b) => value(a) - value(b));
  const max = value(rows.at(-1));
  for (const row of rows) {
    for (const cell of row.cells) {
      cell.hidden = cell.cellIndex !== 0 && cell.cellIndex !== column;
    }
    row.style.setProperty("--length", 100 * value(row) / max + "%");
    row.cells[column].dataset.unit = column === 4 ? " MiB" : " ms";
    body.append(row);
  }
  for (const cell of table.tHead.rows[0].cells) {
    cell.hidden = cell.cellIndex !== 0 && cell.cellIndex !== column;
  }
  document.querySelector(".note").textContent = descriptions[column - 1];
}

picker.addEventListener("change", compare);
compare();
table.classList.add("chart");
picker.hidden = false;
