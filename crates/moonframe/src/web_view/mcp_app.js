// Injected at document start in every frame. WebRTC's network paths
// (including ICE) aren't ordinary subresource requests covered by CSP.
for (const name of ["RTCPeerConnection", "webkitRTCPeerConnection", "RTCIceGatherer"]) {
  Object.defineProperty(window, name, { value: undefined, configurable: false, writable: false });
}
