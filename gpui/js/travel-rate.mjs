// @openmouse/protocol's Keychron driver reads button travel every 50 ms, which
// draws as visible steps. This asks again almost as soon as it can; the driver
// skips a turn while its last read is unanswered, so the mouse sets the pace.
//
// Delete this if the protocol package lets the caller choose the interval. If
// the file changes so the edit no longer applies, it is bundled as published.
import fs from "node:fs";

const FROM = "            }, 50);\n        return () => {\n            this.depthListeners.delete(listener);";
const TO = "            }, 4);\n        return () => {\n            this.depthListeners.delete(listener);";

export const travelRate = {
  name: "travel-rate",
  setup(build) {
    build.onLoad({ filter: /protocol[\\/]dist[\\/]drivers[\\/]keychron[\\/]mouse-8k-hid\.js$/ }, (args) => {
      const parts = fs.readFileSync(args.path, "utf8").replace(/\r\n/g, "\n").split(FROM);
      if (parts.length === 2) return { contents: parts.join(TO), loader: "js" };
      return { warnings: [{ text: "travel-rate no longer applies; see js/travel-rate.mjs" }] };
    });
  },
};
