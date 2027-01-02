// Local demonstration only. Nothing here has a bridge to the bootloader.
function startup(panel) {
  const original = ['microSD card','USB drive','NVMe SSD','Network'];
  let order = original.slice(), dragged;
  const list = panel.querySelector('ol');
  const result = panel.querySelector('output');
  function move(from,to) {
    if (from === to || from == null) return;
    order.splice(to,0,order.splice(from,1)[0]);
    refresh();
  }
  function refresh() {
    list.replaceChildren();
    order.forEach((name,i) => {
      const row = document.createElement('li');
      row.draggable = true;
      row.textContent = (i+1) + '.  ' + name;
      row.ondragstart = e => {
        dragged = i;
        e.dataTransfer.setData('text/plain',name);
      };
      row.ondragover = e => e.preventDefault();
      row.ondrop = e => {
        e.preventDefault();
        move(dragged,i);
        dragged = undefined;
      };
      row.ondragend = () => { dragged = undefined; };
      for (const dir of [-1,1]) {
        const control = button(row,dir < 0 ? '↑' : '↓',() => move(i,i+dir));
        control.disabled = !order[i+dir];
        control.setAttribute('aria-label','Move '+name+(dir < 0 ? ' up' : ' down'));
      }
      list.append(row);
    });
    result.textContent = 'Try ' + order[0] + ' first · ' + panel.querySelector('select').value;
  }
  panel.querySelector('select').onchange = refresh;
  panel.querySelector('#restore').onclick = () => {
    order = original.slice();
    panel.querySelector('select').selectedIndex = 0;
    refresh();
  };
  refresh();
}
