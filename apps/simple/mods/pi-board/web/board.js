const $ = selector => document.querySelector(selector);
const canvas = $('canvas'), labels = $('#labels'), search = $('input');
const icons = {
  pcie:'M2 4H18V14H2ZM5 15V18M8 15V18M11 15V18M15 15V18',
  keyboard:'M1 4H19V16H1ZM5 8H6M9 8H10M13 8H14M6 12H14',
  boot:'M4 4H16V16H4ZM8 1V4M12 1V4M8 16V19M12 16V19M1 8H4M1 12H4M16 8H19M16 12H19',
  board:'M2 4H18V16H2ZM6 8H10V12H6ZM14 7V9M14 12V13',
  pins:'M3 4H17V16H3ZM7 8H8M12 8H13M7 12H8M12 12H13',
  bus:'M4 5H14M11 2L14 5L11 8M16 15H6M9 12L6 15L9 18',
  power:'M11 1L4 11H9L8 19L16 8H11Z',
  hdmi:'M2 6H18V11L15 14H5L2 11ZM6 10H14',
  usb:'M2 8H7V12H2ZM7 6H14V14H7ZM14 8H18V12H14',
  ethernet:'M2 4H18V16H2ZM5 8V11H8V13H12V11H15V8ZM7 4V6M10 4V6M13 4V6',
  card:'M5 18V6L9 2H15V18ZM10 5V8M13 5V8',
  camera:'M2 6H6L8 3H12L14 6H18V16H2ZM13 11A3 3 0 1 0 7 11A3 3 0 1 0 13 11',
  fan:'M10 10C-1 11 4 1 8 3ZM10 10C9 -1 19 4 17 8ZM10 10C21 9 16 19 12 17ZM10 10C11 21 1 16 3 12Z',
};

// Camera centre (mm), yaw, pitch and visible width. A plug's resting
// position is fully inserted. Travel takes it out along the socket axis.
const home = [44,28,4,0,60,126];
const header = [32.5,51,7,0,69,64];
const ports = {
  board: {name:'Overview', view:home, title:'Drag to rotate · Scroll to zoom', info:'BCM2712 · 4 cores at 2.4 GHz · Up to 16 GB RAM'},
  boot: {name:'EEPROM', view:[44,28,4,0,56,175]},
  keyboard: {name:'Pi 500+', view:[156,61,0,0,42,355], info:'Open the keyboard to find its M.2 slot.'},
  pins: {name:'GPIO', view:header},
  power: {name:'USB-C power', view:[12,-6,3,-32,25,52], travel:[0,-14,0], info:'USB-C supplies power. The two smaller sockets beside it are for displays.'},
  hdmi: {name:'HDMI 0', view:[28,-6,3,-30,26,52], travel:[0,-13,0], info:'Micro HDMI (4K at 60 Hz) for the first display, nearest the USB-C power port.'},
  hdmi1: {name:'HDMI 1', view:[40,-6,3,-30,26,52], travel:[0,-13,0], plug:'hdmi', shift:[13.5,0,0], info:'A second micro HDMI display connects beside the camera ribbons.'},
  usb: {name:'USB 3', view:[94,29,11,60,22,65], travel:[21,0,0], info:'The two blue USB-A ports (5 Gbit/s) are for fast peripherals such as external drives.'},
  usb2: {name:'USB 2', view:[94,47,11,60,22,65], travel:[21,0,0], plug:'usb', shift:[0,17.9,0], info:'The two black USB-A ports (480 Mbit/s) suit a mouse and keyboard.'},
  ethernet: {name:'Ethernet', view:[94,10,7,57,22,67], travel:[21,0,0], info:'Connect an RJ45 cable to the Gigabit Ethernet port (1 Gbit/s).'},
  card: {name:'microSD', view:[-6,28,0,-63,-26,56], travel:[-21,0,0], info:'The microSD slot is underneath the board, opposite the USB ports.'},
  camera: {name:'Camera', view:[55,9,9,32,32,66], travel:[0,0,10], info:'Either CAM/DISP connector takes a camera or display ribbon. This is CAM/DISP 0.'},
  pcie: {name:'PCIe', view:[2,30,8,-26,31,56], travel:[0,0,10], info:'This ribbon connector links a PCIe accessory such as an M.2 adapter.'},
  fan: {name:'Fan', view:[66,52,9,23,32,48], travel:[0,0,10], info:'The four-pin connector powers and controls a cooling fan.'},
};
// Physical order from pin 1, with common signal names.
const pins = [
  '3.3 V','5 V','GPIO 2 · I²C SDA','5 V','GPIO 3 · I²C SCL','Ground','GPIO 4 · GPCLK0','GPIO 14 · UART TX',
  'Ground','GPIO 15 · UART RX','GPIO 17','GPIO 18 · PWM','GPIO 27','Ground','GPIO 22','GPIO 23',
  '3.3 V','GPIO 24','GPIO 10 · SPI MOSI','Ground','GPIO 9 · SPI MISO','GPIO 25','GPIO 11 · SPI SCLK','GPIO 8 · SPI CE0',
  'Ground','GPIO 7 · SPI CE1','GPIO 0 · ID_SD','GPIO 1 · ID_SC','GPIO 5','Ground','GPIO 6','GPIO 12 · PWM',
  'GPIO 13 · PWM','Ground','GPIO 19 · PWM','GPIO 16','GPIO 26','GPIO 20','Ground','GPIO 21',
];
const groups = {i2c:'I²C',spi:'SPI',uart:'UART',pwm:'PWM',ground:'Ground'};
let current = 'board', selected = 0, matches = [], connected = false;
let pose = home.slice(), distance = 1, draw, motion, frame, drag;

function button(parent,text,action) {
  const el = document.createElement('button');
  el.textContent = text;
  el.onclick = action;
  parent.append(el);
  return el;
}
function menu(key,name,icon) {
  $('#pages').add(new Option(name,key));
  const item = button($('nav'),name,() => choose(key));
  item.dataset.key = key;
  item.insertAdjacentHTML('afterbegin',`<svg viewBox="0 0 20 20" aria-hidden="true"><path d="${icons[icon]}"/></svg>`);
}
menu('board','Overview','board');
$('nav').insertAdjacentHTML('beforeend','<h2>Header</h2>');
menu('pins','GPIO','pins');
for (const key in groups) menu(key,groups[key],'bus');
$('nav').insertAdjacentHTML('beforeend','<h2>Ports</h2>');
for (const [key,port] of Object.entries(ports)) {
  if (port.travel) menu(key,port.name,port.plug || key);
}

$('nav').insertAdjacentHTML('beforeend','<h2>System</h2>');
menu('boot','EEPROM','boot');
menu('keyboard','Pi 500+','keyboard');
startup($('#boot'));
$('#pages').onchange = e => choose(e.target.value);
let opening = 0, keyboardReady = false, wiring = false;
const socket = [84,38,-6,-30,50,130];
const wires = {1:['3.3 V','#f04444'],3:['SDA','#008aff'],5:['SCL','#f6bd00'],9:['Ground','#35353b']};
function functionsFor(number) {
  const gpio = /^GPIO (\d+)/.exec(pins[number-1]);
  return gpio ? ['Digital I/O',...signals[gpio[1]].split(' '),'PIO'] : [];
}
function detail(title,text) {
  $('#signals').replaceChildren();
  $('#detail strong').textContent = title;
  $('#detail p').textContent = text;
}
function selectPin(number) {
  selected = number;
  for (const el of $('#pins').children) el.setAttribute('aria-pressed',Number(el.textContent) === number);
  if (number) {
    detail('Pin ' + number + ' · ' + pins[number-1],wiring && wires[number] ? wires[number][0] : '');
    for (const signal of functionsFor(number)) {
      const chip = document.createElement('span');
      chip.textContent = signal.replaceAll('_',' ');
      $('#signals').append(chip);
    }
  } else if (wiring) detail('I²C · Four wires','1  Power (3.3 V)  ·  3  Data (SDA)  ·  5  Clock (SCL)  ·  9  Ground');
  else if (!matches.length) detail('No matching pins','Try GPIO 2, SDA, GND or a physical pin number.');
  else if (!search.value) detail('40-pin header','Choose a physical pin. The top row is even, the bottom row odd.');
  else detail(matches.length + ' matching pins','Physical pins ' + matches.join(', '));
  schedule();
}
function normalize(text) {
  return text.toLowerCase().replaceAll('²','2').replace(/[ ._]/g,'').replace('gnd','ground');
}
function pinMatches(number,name,q) {
  if (wiring) return Boolean(wires[number]);
  if (/^\d+$/.test(q)) return number === Number(q);
  const signal = normalize(name);
  if (/^gpio\d+$/.test(q)) return signal.split('·')[0] === q;
  if (q === 'scl') return signal.endsWith('scl');
  return signal.includes(q) || (q.length > 3 && functionsFor(number).some(f => normalize(f).includes(q)));
}
function filterPins() {
  const q = normalize(search.value);
  matches = [];
  pins.forEach((name,i) => {
    const hit = pinMatches(i+1,name,q);
    if (hit) matches.push(i+1);
    $('#pins').children[i].classList.toggle('match',Boolean(q && hit));
  });
  selectPin(matches.length === 1 ? matches[0] : 0);
}
pins.forEach((name,i) => {
  const el = button($('#pins'),i+1,() => selectPin(i+1));
  el.title = 'Pin ' + (i+1) + ' · ' + name;
  el.setAttribute('aria-label',el.title);
  el.style.gridArea = `${i%2 ? 1 : 2} / ${1+Math.floor(i/2)}`;
  el.style.setProperty('--pin',name === 'Ground' ? '#828797' : name.endsWith('V') ? '#ef8667' : '#30ae85');
});
search.oninput = () => {
  wiring = false;
  $('#pages').value = 'pins';
  $('h1').textContent = 'GPIO';
  for (const el of document.querySelectorAll('nav button')) el.setAttribute('aria-pressed',el.dataset.key === 'pins');
  filterPins();
};

function choose(key,insert=false) {
  $('#pages').value = key;
  if (current === 'keyboard' && key !== 'keyboard') pose = home.slice();
  wiring = key === 'i2c';
  opening = 0;
  current = groups[key] ? 'pins' : key;
  const port = ports[current];
  for (const el of document.querySelectorAll('nav button')) el.setAttribute('aria-pressed',el.dataset.key === key);
  $('h1').textContent = key === 'keyboard' ? 'Raspberry Pi 500+' : key === 'board' ? 'Raspberry Pi 5' : groups[key] || port.name;
  $('#stage').classList.toggle('whole',current === 'board');
  $('#boot').hidden = key !== 'boot';
  $('#detail').hidden = key === 'boot';
  $('#lid').hidden = key !== 'keyboard';
  $('#lid').textContent = 'Open case';
  if (key === 'keyboard') {
    pose = port.view.slice();
    loadKeyboard();
  } else if (draw) $('#status').textContent = '';
  $('#gpio').hidden = current !== 'pins';
  $('#plug').hidden = !port.travel;
  if (current === 'pins') {
    search.value = groups[key] || '';
    filterPins();
  } else detail(port.title || port.name,port.info);
  connected = insert;
  distance = 1;
  animate(port.view,insert ? 0 : 1);
}
async function loadKeyboard() {
  if (!draw || keyboardReady) return;
  $('#status').textContent = 'Loading keyboard…';
  try {
    await draw.loadKeyboard();
    keyboardReady = true;
    if (current === 'keyboard') $('#status').textContent = '';
    schedule();
  } catch (error) {
    console.error(error);
    if (current === 'keyboard') $('#status').textContent = 'Could not load the keyboard.';
  }
}
$('#lid').onclick = () => {
  const close = !$('#plug').hidden;
  $('#plug').hidden = close;
  $('#lid').textContent = close ? 'Open case' : 'Close case';
  connected = false;
  distance = 1;
  if (close) detail('Pi 500+',ports.keyboard.info);
  else detail('M.2 · PCIe 2.0','M key · 2230, 2242, 2260 or 2280');
  animate(close ? ports.keyboard.view : socket,1,close ? 0 : 1);
};
function animate(target,end,lid=opening) {
  $('#plug').textContent = connected ? 'Disconnect' : 'Connect';
  if (current === 'keyboard') $('#plug').textContent = connected ? 'Remove SSD' : 'Insert SSD';
  const duration = matchMedia('(prefers-reduced-motion: reduce)').matches ? 0 : lid !== opening ? 1100 : 470;
  const start = pose.slice();
  start[3] -= 360*Math.round((start[3]-target[3])/360);
  motion = {start,target,lid,initial:opening,from:distance,end,time:performance.now(),duration};
  schedule();
}
$('#plug').onclick = () => {
  connected = !connected;
  animate(motion?.target || pose.slice(),connected ? 0 : 1,motion?.lid ?? opening);
};
$('#reset').onclick = () => choose('board');

function schedule() {
  if (!frame && draw) frame = requestAnimationFrame(paint);
}
function paint(now) {
  frame = null;
  if (motion) {
    const {start,target,time,duration,from,end} = motion;
    const t = duration ? Math.min(1,Math.max(0,(now-time)/duration)) : 1;
    const k = t*t*(3-2*t);
    pose = target.map((v,i) => start[i]+(v-start[i])*k);
    opening = motion.initial + (motion.lid-motion.initial)*k;
    distance = from+(end-from)*k;
    if (t === 1) motion = null;
    else schedule();
  }
  const w = canvas.clientWidth, h = canvas.clientHeight;
  if (!w || !h) return;
  const ratio = Math.min(devicePixelRatio,2);
  if (canvas.width !== Math.round(w*ratio)) canvas.width = Math.round(w*ratio);
  if (canvas.height !== Math.round(h*ratio)) canvas.height = Math.round(h*ratio);
  const view = camera(pose,w,h);
  const {travel,shift,plug} = ports[current];
  const offset = travel?.map((v,i) => v*distance + (shift?.[i] || 0));
  if (current === 'keyboard') draw(view,null,[-12*distance,0,7*distance],opening);
  else draw(view,travel && (plug || current),offset);
  labels.replaceChildren();
  if (motion || drag) return;
  if (current === 'board' && pose[5] >= 105) overview(view,w);
  if (current === 'pins' && pose[4] > 10) pinLabels(view);
}

// Leader lines start at the actual connector. Offset text away from the edge.
function overview({project,scale},width) {
  const small = width < 490;
  const occupied = [];
  function label(key,point,dx,dy,text=ports[key].name) {
    const [x,y] = project(point);
    const angle = pose[3]*Math.PI/180;
    [dx,dy] = [dx*Math.cos(angle)-dy*Math.sin(angle),dx*Math.sin(angle)+dy*Math.cos(angle)];
    const length = Math.hypot(dx,dy)*scale;
    const a = Math.atan2(dy,dx);
    const line = document.createElement('i');
    line.style.cssText = `left:${x}px;top:${y}px;width:${length}px;transform:rotate(${a}rad)`;
    labels.append(line);
    const el = button(labels,text,() => choose(key));
    const left = x + scale*dx + Math.cos(a)*el.offsetWidth/2;
    const top = y + scale*dy + Math.sin(a)*el.offsetHeight/2;
    const half = el.offsetWidth/2;
    if (top < 10 || top > canvas.clientHeight-10 ||
        occupied.some(([cx,cy,r]) => Math.abs(cx-left)<r+half-4 && Math.abs(cy-top)<19)) {
      el.remove();
      line.remove();
      return;
    }
    occupied.push([left,top,half]);
    el.style.left = Math.max(el.offsetWidth/2,Math.min(width-el.offsetWidth/2,left))+'px';
    el.style.top = top+'px';
  }
  label('pins',[32.5,54,10],0,-4,'40-pin GPIO');
  label('fan',[67,54,6],0,-5);
  label('usb2',[88,47,10],3,0);
  label('usb',[88,29,10],3,0);
  label('ethernet',[88,10,7],3,0);
  label('pcie',[1,34,4],-3,0);
  label('card',[0,24,0],-3,0);
  label('power',[11,-1,1],-3,5,'USB-C');
  label('hdmi',[26,-1,1],0,5,small ? 'HDMI' : 'HDMI 0');
  if (!small) label('hdmi1',[40,-1,1],0,5);
  label('camera',[55,1,2],4,7);
}
function pinLabels({project,scale}) {
  pins.forEach((name,i) => {
    const [x,y] = project([8.37+Math.floor(i/2)*2.54,51.23+(i%2)*2.54,9.8]);
    const el = button(labels,'',() => selectPin(i+1));
    el.title = 'Pin ' + (i+1) + ' · ' + name;
    el.setAttribute('aria-label',el.title);
    el.className = 'pin';
    if (wiring && wires[i+1]) {
      const [text,color] = wires[i+1];
      const dx = (i === 0 ? -1 : i === 4 ? 1 : i === 8 ? 1.6 : 0)*scale;
      const dy = Math.min(y-18,scale*(i === 2 || i === 8 ? 10 : 7));
      const line = document.createElement('i');
      line.style.cssText = `left:${x}px;top:${y}px;background:${color};height:2px;opacity:1;width:${Math.hypot(dx,dy)}px;transform:rotate(${Math.atan2(-dy,dx)}rad)`;
      const name = document.createElement('b');
      name.textContent = text;
      name.style.cssText = `left:${x+dx}px;top:${y-dy-3}px`;
      labels.append(line,name);
    }
    const lit = selected ? selected === i+1 : search.value && matches.includes(i+1);
    el.style.cssText = `left:${x}px;top:${y}px;width:${1.5*scale}px;height:${1.5*scale}px;opacity:${lit ? 1 : 0}`;
    if (wiring && wires[i+1]) el.style.background = wires[i+1][1];
  });
}

function interrupt() {
  if (motion) {
    pose = motion.target.slice();
    opening = motion.lid;
  }
  motion = null;
  distance = connected ? 0 : 1;
}
function zoom(factor) {
  interrupt();
  pose[5] = Math.max(22,Math.min(540,pose[5]*factor));
  schedule();
}
$('#in').onclick = () => zoom(.8);
$('#out').onclick = () => zoom(1.25);
canvas.onwheel = e => {
  e.preventDefault();
  zoom(Math.exp(e.deltaY*(e.ctrlKey ? .012 : .002)));
};
canvas.onpointerdown = e => {
  if (!e.isPrimary) return;
  interrupt();
  schedule();
  canvas.setPointerCapture(e.pointerId);
  drag = {x:e.clientX,y:e.clientY,yaw:pose[3],pitch:pose[4]};
};
canvas.onpointermove = e => {
  if (!drag || !e.isPrimary) return;
  interrupt();
  pose[3] = drag.yaw + (e.clientX-drag.x)*.48;
  pose[4] = Math.max(-90,Math.min(90,drag.pitch+(e.clientY-drag.y)*.48));
  schedule();
};
canvas.onlostpointercapture = () => { drag = null; schedule(); };
canvas.ondblclick = () => choose('board');
new ResizeObserver(schedule).observe(canvas);
let revision;
choose('board');
window.moonframe?.listen(data => {
  document.documentElement.style.colorScheme = data.dark ? 'dark' : 'light';
  if (revision === data.revision) return;
  revision = data.revision;
  choose(data.focus,data.focus === 'hdmi');
  if (data.focus === 'keyboard') $('#lid').click();
});
renderer(canvas).then(render => {
  draw = render;
  $('#status').textContent = '';
  if (current === 'keyboard') loadKeyboard();
  schedule();
}).catch(error => {
  console.error(error);
  $('#status').textContent = 'Could not load the 3D board. WebGL 2 is required.';
});
