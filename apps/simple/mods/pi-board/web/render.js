// Orthographic camera in board millimetres. Labels and GPU use the same axes.
function camera([x, y, z, yaw, pitch, span], width, height) {
  const a = yaw * Math.PI / 180, b = pitch * Math.PI / 180;
  const c = Math.cos(a), s = Math.sin(a), u = Math.cos(b), v = Math.sin(b);
  const right = [c, s, 0], up = [-s*v, c*v, u], eye = [s*u, -c*u, v];
  const scale = Math.min(width / span, height / (span * 0.64));
  function project([px, py, pz]) {
    const dot = axis => axis[0]*(px-x) + axis[1]*(py-y) + axis[2]*(pz-z);
    return [width/2 + dot(right)*scale, height/2 - dot(up)*scale];
  }
  return {right, up, eye, center: [x,y,z], scale, project};
}

const vertex = `#version 300 es
in vec3 position;
in vec2 normal;
in float material, occlusion;
uniform vec3 low, high, offset, center, right, up, eye;
uniform vec2 scale;
uniform vec4 sheet;
uniform float opening;
uniform vec4 palette[32];
uniform float printed[32];
out vec3 n;
out vec4 color;
out float light;
out vec2 uv;
out float ink;
void main() {
  vec3 p = mix(low, high, position) + offset;
  uv = (p.xy - offset.xy - sheet.xy) / (sheet.zw - sheet.xy);
  uv.y = 1. - uv.y;
  // The Pi 500+ cover rotates around its rear edge.
  float angle = radians(174.05) * opening;
  mat2 fold = mat2(cos(angle),-sin(angle),sin(angle),cos(angle));
  vec2 hinge = vec2(123.4,-4.864);
  p.yz = fold * (p.yz - hinge) + hinge + opening * vec2(1.5,5.51);
  vec3 q = p - center;
  gl_Position = vec4(vec2(dot(q,right),dot(q,up))*scale, -dot(q,eye)/180., 1.);
  n = vec3(normal, 1. - abs(normal.x) - abs(normal.y));
  if (n.z < 0.) n.xy = (1. - abs(n.yx)) * mix(vec2(-1.),vec2(1.),step(vec2(0.),n.xy));
  n = normalize(n);
  color = palette[int(material)];
  light = occlusion;

  ink = n.z > .6 ? printed[int(material)] : 0.;
  n.yz = fold * n.yz;
}`;

const fragment = `#version 300 es
precision highp float;
in vec3 n;
in vec4 color;
in float light;
in vec2 uv;
in float ink;
uniform sampler2D silk;
uniform vec3 eye, right;
out vec4 pixel;
void main() {
  vec3 N = normalize(n);
  vec3 r = reflect(-eye,N);
  float strip = pow(abs(dot(r,right)), 5.);
  float studio = .44 + .57*max(r.z,0.) + .65*strip;
  float diffuse = .68 + .38*dot(N,normalize(vec3(-.4,-.55,1.)));
  vec3 rgb = color.rgb * mix(diffuse, studio, color.a);
  vec4 mark = texture(silk,uv);
  rgb = mix(rgb,mark.rgb,mark.a*ink);
  rgb += vec3(.009 * pow(1.-abs(dot(N,eye)),2.));
  rgb *= .24 + .9*light;
  pixel = vec4(pow(max(rgb,vec3(0.)),vec3(.4545)),1.);
}`;

async function renderer(canvas) {
  const gl = canvas.getContext('webgl2', {antialias:true});
  if (!gl) throw Error('WebGL 2 is unavailable');
  const program = gl.createProgram();
  for (const [kind,source] of [[gl.VERTEX_SHADER,vertex],[gl.FRAGMENT_SHADER,fragment]]) {
    const shader = gl.createShader(kind);
    gl.shaderSource(shader,source);
    gl.compileShader(shader);
    if (!gl.getShaderParameter(shader,gl.COMPILE_STATUS)) throw Error(gl.getShaderInfoLog(shader));
    gl.attachShader(program,shader);
  }
  gl.linkProgram(program);
  if (!gl.getProgramParameter(program,gl.LINK_STATUS)) throw Error(gl.getProgramInfoLog(program));
  gl.useProgram(program);
  gl.enable(gl.DEPTH_TEST);
  const uniforms = {};
  const uniform = name => uniforms[name] ??= gl.getUniformLocation(program,name);
  async function load({count,indices,box,bytes,ink,flat}) {
    const texture = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D,texture);
    if (ink) {
      const image = new Image();
      image.src = 'data:image/png;base64,' + ink;
      await image.decode();
      gl.bindTexture(gl.TEXTURE_2D,texture);
      gl.texImage2D(gl.TEXTURE_2D,0,gl.RGBA,gl.RGBA,gl.UNSIGNED_BYTE,image);
      gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_WRAP_S,gl.CLAMP_TO_EDGE);
      gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_WRAP_T,gl.CLAMP_TO_EDGE);
    } else {
      gl.texImage2D(gl.TEXTURE_2D,0,gl.RGBA,1,1,0,gl.RGBA,gl.UNSIGNED_BYTE,null);
    }
    gl.generateMipmap(gl.TEXTURE_2D);
    const raw = atob(bytes);
    const compressed = new Uint8Array(raw.length);
    for (let i=0; i<raw.length; i++) compressed[i] = raw.charCodeAt(i);
    const stream = new Blob([compressed]).stream().pipeThrough(new DecompressionStream('gzip'));
    const buffer = await new Response(stream).arrayBuffer();
    const source = new Uint8Array(buffer,0,count*10);
    const vertices = new Uint8Array(source.length);
    for (let i=0; i<10; i++) {
      for (let j=0; j<count; j++) vertices[j*10+i] = source[i*count+j];
    }
    const faces = new Uint32Array(indices);
    const bytesView = new Uint8Array(buffer,source.length);
    for (let i=0; i<4; i++) {
      for (let j=0; j<indices; j++) faces[j] |= bytesView[i*indices+j] << (8*i);
    }
    for (let i=1; i<indices; i++) faces[i] += faces[i-1];
    const materials = new Float32Array(buffer.slice(source.length+faces.byteLength));
    const palette = [], printed = [];
    for (let i=0; i<materials.length; i+=8) {
      palette.push(...materials.subarray(i,i+4));
      printed.push(materials[i+5]);
    }
    const vao = gl.createVertexArray();
    gl.bindVertexArray(vao);
    gl.bindBuffer(gl.ARRAY_BUFFER,gl.createBuffer());
    gl.bufferData(gl.ARRAY_BUFFER,vertices,gl.STATIC_DRAW);
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER,gl.createBuffer());
    gl.bufferData(gl.ELEMENT_ARRAY_BUFFER,faces,gl.STATIC_DRAW);
    function attribute(name,size,type,offset) {
      const loc = gl.getAttribLocation(program,name);
      gl.enableVertexAttribArray(loc);
      gl.vertexAttribPointer(loc,size,type,name !== 'material',10,offset);
    }
    attribute('position',3,gl.UNSIGNED_SHORT,0);
    attribute('material',1,gl.UNSIGNED_BYTE,6);
    attribute('occlusion',1,gl.UNSIGNED_BYTE,7);
    attribute('normal',2,gl.BYTE,8);
    return (offset=[0,0,0],opening=0) => {
      gl.bindTexture(gl.TEXTURE_2D,texture);
      gl.uniform4fv(uniform('sheet'),flat);
      gl.uniform1f(uniform('opening'),opening);
      gl.bindVertexArray(vao);
      gl.uniform3fv(uniform('low'),box.slice(0,3));
      gl.uniform3fv(uniform('high'),box.slice(3));
      gl.uniform3fv(uniform('offset'),offset);
      gl.uniform4fv(uniform('palette'),palette);
      gl.uniform1fv(uniform('printed'),printed);
      gl.drawElements(gl.TRIANGLES,indices,gl.UNSIGNED_INT,0);
    };
  }
  const pieces = {};
  async function unpack(bundle) {
    await Promise.all(Object.entries(bundle).map(async ([key,mesh]) => {
      pieces[key] = await load(mesh);
    }));
  }
  await unpack(models);
  let loading;
  function render(view,plug,offset,opening) {
    gl.viewport(0,0,canvas.width,canvas.height);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    for (const key of ['right','up','eye','center']) gl.uniform3fv(uniform(key),view[key]);
    gl.uniform2f(uniform('scale'),2*view.scale/canvas.clientWidth,2*view.scale/canvas.clientHeight);
    if (opening !== undefined) {
      if (!pieces.base || !pieces.lid || !pieces.ssd) return;
      pieces.base();
      pieces.lid(undefined,opening);
      if (opening > .98) pieces.ssd(offset);
      return;
    }
    pieces.board();
    if (plug) pieces[plug](offset);
  }
  // Load the other board only when someone opens it.
  render.loadKeyboard = () => loading ??= new Promise((resolve,reject) => {
    const script = document.createElement('script');
    script.src = 'keyboard.js';
    script.onload = () => unpack(keyboard).then(resolve,reject);
    script.onerror = reject;
    document.head.append(script);
  });
  return render;
}
