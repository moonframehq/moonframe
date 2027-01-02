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
  function deck(stations, theme) {
    vertices.length = 0;
    for (const [index, station] of stations.entries()) {
      origin = station.x;
      ShiftThemes.draw(theme, index, station.status, box);
    }
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(vertices), gl.STATIC_DRAW);
  }
  function draw(angle, pitch, scale, cx, cy) {
    const w = canvas.clientWidth,
      h = canvas.clientHeight,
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
