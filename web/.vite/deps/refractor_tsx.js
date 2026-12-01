import {
  jsx
} from "./chunk-TYLED7KK.js";
import "./chunk-W2Y2KR2L.js";
import {
  typescript
} from "./chunk-KDMN4WY6.js";
import "./chunk-D54ZAV2N.js";
import "./chunk-NF64DYDB.js";
import "./chunk-DC5AMYBS.js";

// node_modules/refractor/lang/tsx.js
tsx.displayName = "tsx";
tsx.aliases = [];
function tsx(Prism) {
  Prism.register(jsx);
  Prism.register(typescript);
  (function(Prism2) {
    var typescript2 = Prism2.util.clone(Prism2.languages.typescript);
    Prism2.languages.tsx = Prism2.languages.extend("jsx", typescript2);
    delete Prism2.languages.tsx["parameter"];
    delete Prism2.languages.tsx["literal-property"];
    var tag = Prism2.languages.tsx.tag;
    tag.pattern = RegExp(
      /(^|[^\w$]|(?=<\/))/.source + "(?:" + tag.pattern.source + ")",
      tag.pattern.flags
    );
    tag.lookbehind = true;
  })(Prism);
}
export {
  tsx as default
};
//# sourceMappingURL=refractor_tsx.js.map
