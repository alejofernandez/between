// WebRTC can send data to any address, and the content security policy does not
// cover it. The viewer imports this module before any other, so that no later code
// can reach the constructors. A frame that the viewer creates has its own, but it
// is a different opaque origin, so the viewer cannot take them from there.
const names = /^(?:RTC|webkitRTC|mozRTC)/;

/** Remove every WebRTC global of a scope. Throws if one stays. */
export function removeWebRtc(scope: object) {
  for (const name of Object.getOwnPropertyNames(scope)) {
    if (!names.test(name)) continue;
    Reflect.deleteProperty(scope, name);
    if (name in scope) throw new Error("WebRTC could not be removed");
  }
}

// An error here stops the whole script, so the viewer never creates a channel.
removeWebRtc(globalThis);
