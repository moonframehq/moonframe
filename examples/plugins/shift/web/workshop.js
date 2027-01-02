// A chamfered box mesh for the entire deck. Rebuild on station changes,
// then orbit with two projection vectors and a single draw call.
function workshop(canvas) {
  const gl = canvas.getContext("webgl", { antialias: true, alpha: true });
  if (!gl) return null;
  const program = gl.createProgram();
  function attach(type, source) {
    const shader = gl.createShader(type);
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) throw Error(gl.getShaderInfoLog(shader));
    gl.attachShader(program, shader);
    gl.deleteShader(shader);
  }
  attach(
    gl.VERTEX_SHADER,
    `
    attribute vec3 position, color;
    uniform vec3 right, up, depth;
    uniform vec2 center;
    varying lowp vec3 rgb;
    void main() {
      rgb = color;
      gl_Position = vec4(center + vec2(dot(right,position),dot(up,position)),dot(depth,position),1.);
    }`,
  );
  attach(
    gl.FRAGMENT_SHADER,
    `
    varying lowp vec3 rgb;
    void main() { gl_FragColor = vec4(rgb,1.); }`,
  );
  gl.linkProgram(program);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw Error(gl.getProgramInfoLog(program));
  gl.useProgram(program);
  gl.enable(gl.DEPTH_TEST);
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
  for (const [offset, name] of [
    [0, "position"],
    [12, "color"],
  ]) {
    const index = gl.getAttribLocation(program, name);
    gl.enableVertexAttribArray(index);
    gl.vertexAttribPointer(index, 3, gl.FLOAT, false, 24, offset);
  }
  const uniform = (name) => gl.getUniformLocation(program, name);
  const right = uniform("right"),
    up = uniform("up"),
    depth = uniform("depth"),
    center = uniform("center");
  const vertices = [];
  let origin = 0;
  function box(x, y, z, w, h, d, color, radius = 0) {
    const a = w / 2,
      b = h / 2,
      c = d / 2;
    const r = Math.min(radius, a, b, c);
    const tint = [color >> 16, (color >> 8) & 255, color & 255];
    function face(p, q, s, t, k) {
      for (const v of [p, q, s, p, s, t]) {
        vertices.push(
          origin + x + v[0],
          y + v[1],
          z + v[2],
          (tint[0] * k) / 255,
          (tint[1] * k) / 255,
          (tint[2] * k) / 255,
        );
      }
    }
    // Octagonal profile in the XY plane, extruded along the viewing axis.
    const ring = [
      [-a + r, b],
      [a - r, b],
      [a, b - r],
      [a, -b + r],
      [a - r, -b],
      [-a + r, -b],
      [-a, -b + r],
      [-a, b - r],
    ];
    const front = ring.map(([i, j]) => [i, j, c]);
    const back = ring.map(([i, j]) => [i, j, -c]);
    for (let i = 0; i < 8; i++) {
      if (!r && i % 2) continue;
      const j = (i + 1) % 8;
      face(front[i], front[j], back[j], back[i], [1.16, 0.99, 0.67, 0.54, 0.45, 0.62, 0.86, 1.04][i]);
    }
    for (const side of [front, back]) {
      const light = side === front ? 0.94 : 0.76;
      face(side[0], side[1], side[4], side[5], light);
      if (r) {
        face(side[1], side[2], side[3], side[4], light);
        face(side[5], side[6], side[7], side[0], light);
      }
    }
  }
  const ink = 0x20253e,
    white = 0xffefd7,
    steel = 0x586681;
  function robot(paint, lamp, sleeping) {
    // Treads, joints, suit, antenna and the inset face glass.
    for (const side of [-1, 1]) {
      box(0.31 * side, 0.2, 0.02, 0.48, 0.34, 0.72, ink, 0.1);
      box(0.31 * side, 0.23, 0.07, 0.4, 0.24, 0.7, white, 0.07);
      box(0.61 * side, 0.66, 0, 0.32, 0.48, 0.5, paint, 0.12);
      box(0.61 * side, 0.48, 0.26, 0.32, 0.31, 0.38, ink, 0.09);
      box(0.61 * side, 0.51, 0.38, 0.25, 0.23, 0.21, white, 0.06);
    }
    box(0, 0.63, 0, 0.94, 0.79, 0.8, white, 0.18);
    box(0, 0.67, 0.41, 0.55, 0.29, 0.04, ink, 0.055);
    for (let i = 0; i < 3; i++)
      box(-0.15 + i * 0.15, 0.67, 0.44, 0.09, 0.13, 0.035, i === 2 ? paint : lamp);
    box(0, 1.08, 0, 0.65, 0.24, 0.55, ink);
    box(0, 1.56, 0, 1.54, 0.97, 1, paint, 0.19);
    box(0, 1.56, 0.49, 1.32, 0.76, 0.16, ink, 0.16);
    box(0, 1.56, 0.56, 1.18, 0.62, 0.06, 0x10192f, 0.11);
    for (const side of [-1, 1]) {
      box(0.255 * side, 1.56, 0.61, 0.135, sleeping ? 0.06 : 0.28, 0.04, lamp, 0.05);
      box(0.81 * side, 1.53, -0.04, 0.18, 0.44, 0.52, white, 0.07);
      box(0.91 * side, 1.53, -0.04, 0.06, 0.23, 0.23, steel);
      box(0.4 * side, 1.4, 0.6, 0.12, 0.035, 0.035, paint);
    }
    box(-0.38, 2.18, -0.07, 0.065, 0.39, 0.065, steel);
    box(-0.38, 2.39, -0.07, 0.2, 0.2, 0.2, lamp, 0.06);
  }
  function deck(stations) {
    vertices.length = 0;
    const width = Math.max(1, stations.length) * 3.6 + 0.7;
    origin = 0;
    box(0, -0.53, 0, width - 0.65, 0.46, 3.19, ink, 0.18);
    box(0, -0.32, 0, width - 0.18, 0.17, 3.51, 0x8699bd, 0.06);
    box(0, -0.19, 0, width, 0.25, 3.61, 0x3e496c, 0.08);
    box(0, -0.06, 0, width - 0.16, 0.12, 3.5, 0x828fae, 0.04);
    for (const side of [-1, 1]) {
      const edge = side * (width / 2 - 0.2);
      for (let i = 0; i < 6; i++)
        box(edge, 0.02, -1.3 + i * 0.52, 0.14, 0.05, 0.32, i % 2 ? ink : 0xffb767);
      box(edge, 0.26, -1.5, 0.19, 0.56, 0.19, ink);
      box(edge, 0.58, -1.5, 0.16, 0.16, 0.16, 0xffd599);
    }
    for (const station of stations) {
      origin = station.x;
      const lamp = parseInt(station.light.slice(1), 16);
      box(0, 0.01, 0, 3.45, 0.06, 3.38, 0x535e80);
      box(0, 0.05, 0, 3.32, 0.04, 3.28, 0x68779b);
      box(0, 0.08, 0, 2.73, 0.04, 2.78, 0x404964);
      box(0, 0.11, 0, 2.61, 0.035, 2.66, 0x596482);
      box(0, 0.13, 0, 1.91, 0.035, 1.22, 0x323953);
      for (const s of [-1, 1]) {
        box(1.34 * s, 0.23, 1.38, 0.24, 0.33, 0.32, white, 0.04);
        box(1.34 * s, 0.41, 1.38, 0.2, 0.05, 0.24, lamp);
        box(1.47 * s, 0.31, -1.25, 0.16, 0.52, 0.16, steel);
      }
      box(0, 0.56, -1.25, 3.05, 0.08, 0.12, white);
      box(0, -0.2, 1.82, 1.9, 0.17, 0.09, ink, 0.05);
      box(0, -0.2, 1.88, 1.68, 0.07, 0.06, lamp);
      for (let i = 0; i < 5; i++) box(-0.6 + i * 0.3, -0.51, 1.61, 0.16, 0.12, 0.06, steel);
      robot(station.paint, lamp, station.status === "Ended");
      // Angled-looking console with illuminated keys.
      box(-0.67, 0.39, 1.04, 0.87, 0.57, 0.43, ink, 0.09);
      box(-0.67, 0.71, 1.04, 1.13, 0.16, 0.55, white, 0.04);
      box(-0.67, 0.8, 1.04, 0.99, 0.04, 0.43, ink);
      for (let i = 0; i < 5; i++)
        box(-1 + i * 0.16, 0.84, 1.14, 0.12, 0.055, 0.1, i === 0 ? lamp : steel);
      box(-0.7, 0.84, 0.97, 0.72, 0.055, 0.08, lamp);
      box(0.93, 0.37, -0.9, 0.62, 0.54, 0.52, ink, 0.06);
      box(0.93, 0.64, -0.9, 0.54, 0.03, 0.4, station.paint);
    }
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(vertices), gl.STATIC_DRAW);
  }
  function draw(angle, pitch, scale, cx, cy) {
    const w = innerWidth,
      h = innerHeight,
      pixel = Math.min(devicePixelRatio, 2);
    if (canvas.width !== Math.round(w * pixel) || canvas.height !== Math.round(h * pixel)) {
      canvas.width = Math.round(w * pixel);
      canvas.height = Math.round(h * pixel);
      gl.viewport(0, 0, canvas.width, canvas.height);
    }
    const c = Math.cos(angle),
      s = Math.sin(angle),
      p = Math.sin(pitch),
      q = Math.cos(pitch);
    gl.uniform3f(right, (c * scale * 2) / w, 0, (-s * scale * 2) / w);
    gl.uniform3f(up, (-s * p * scale * 2) / h, (q * scale * 2) / h, (-c * p * scale * 2) / h);
    gl.uniform3f(depth, (-s * q) / 32, -p / 32, (-c * q) / 32);
    gl.uniform2f(center, (cx * 2) / w - 1, 1 - (cy * 2) / h);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    gl.drawArrays(gl.TRIANGLES, 0, vertices.length / 6);
  }
  return { deck, draw };
}
