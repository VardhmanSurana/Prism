/**
 * CorridorKey Neural Keyer plugin for Prism.
 * The heavy lifting runs in a local Python sidecar installed at runtime;
 * this entrypoint only advertises the editor tool.
 */
export default {
  id: "corridorkey-keyer",
  name: "CorridorKey Neural Keyer",
  version: "1.0.0",

  initialize(context) {
    console.log("[Plugin: corridorkey-keyer] Initializing neural keyer.");
    if (context && context.registerTool) {
      context.registerTool({
        id: "video-keying",
        name: "Neural Key",
        icon: "KeyRound",
        category: "Video & Post-Production",
        description: "Green/blue screen keying with alpha matte and despill"
      });
    }
  },

  onActivate() {
    console.log("[Plugin: corridorkey-keyer] Keyer active.");
  },

  onDeactivate() {
    console.log("[Plugin: corridorkey-keyer] Keyer deactivated.");
  }
};
