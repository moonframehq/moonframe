// Without scripting, each table shows every measurement.
function chart(id, descriptions) {
  const table = document.getElementById(id);
  const picker = table.parentElement.querySelector("fieldset");
  const body = table.tBodies[0];
  const rows = Array.from(body.rows);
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
    table.parentElement.querySelector(".note").textContent = descriptions[column - 1];
  }

  picker.addEventListener("change", compare);
  compare();
  table.classList.add("chart");
  picker.hidden = false;
}

chart("typing", [
  "Median time from a keystroke to the app writing the character back.",
  "95% of keystrokes came back within the time shown.",
  "Median time from launch until the app returned the first typed character.",
  "Median resident memory of the app and its child processes after typing."
]);
chart("paging", [
  "Median time from Page Up or Page Down to the new rows reaching the terminal.",
  "95% of page changes finished within the time shown.",
  "Median time from launch to the last page. Session preparation happened before launch.",
  "Median resident memory of the app and its child processes before paging."
]);
const sessionMetrics = [
  "Median time from sending a prompt to the client reporting completion.",
  "95% of prompts completed within the time shown.",
  "Median time from sending a prompt to the first nonempty text delta.",
  "Median process-tree PSS at turn 100. Shared pages count proportionally."
];
chart("reads", sessionMetrics);
chart("native", sessionMetrics);
const terminalMetrics = [
  "Median time from Enter until the first paragraph’s marker reached the terminal.",
  "Median time from Enter until the second paragraph’s marker reached the terminal.",
  "Median time from Enter until the server received the request headers.",
  "Median resident memory of the client and its child processes after a turn."
];
chart("burst", terminalMetrics);
chart("stream", terminalMetrics);
