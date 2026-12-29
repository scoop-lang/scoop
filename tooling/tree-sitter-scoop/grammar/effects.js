const { commaSep, commaSep1 } = require("./helpers");

module.exports = {
  effect_declaration: ($) =>
    seq(
      optional($.modifiers),
      optional(field("required", "required")),
      "effect",
      field("name", $.identifier),
      optional($.type_parameters),
      optional(seq("(", field("payload", $._type), ")")),
      optional($.handle_visibility),
    ),
  handle_visibility: ($) => seq("{", $.modifier, "handle", "}"),
  effect_alias: ($) =>
    seq(
      optional($.modifiers),
      "effectalias",
      field("name", $.identifier),
      "=",
      $.effect_set,
    ),
  effect_parameter: ($) => seq("effect", field("name", $.identifier)),
  effect_constraint: ($) =>
    seq(field("effect", $.user_type), "!in", field("parameter", $.identifier)),
  _effect_spec: ($) =>
    prec.right(
      choice(
        seq($.effect_row, optional($.effect_exclusion)),
        $.effect_exclusion,
      ),
    ),
  effect_row: ($) => seq("!", $._effect_term),
  _effect_term: ($) =>
    choice($.effect_set, $.qualified_identifier, $.effect_expression),
  effect_expression: ($) =>
    seq(
      "(",
      $._effect_term,
      repeat(choice(seq("+", $._effect_term), seq("-", $.effect_set))),
      ")",
    ),
  effect_set: ($) =>
    seq("{", commaSep(choice($.user_type, $.effect_spread)), "}"),
  effect_spread: ($) => seq("..", optional($.qualified_identifier)),
  effect_exclusion: ($) => seq("forbids", $.effect_set),
  using_parameters: ($) => seq("using", "(", commaSep1($.using_parameter), ")"),
  using_parameter: ($) =>
    seq(field("name", $.identifier), ":", field("type", $.user_type)),
  handle_expression: ($) =>
    prec.dynamic(2, seq("handle", $.handler_list, $.block)),
  handler_list: ($) => seq("(", commaSep1($.handler_item), ")"),
  handler_item: ($) =>
    seq(
      field("effect", $.user_type),
      optional(seq("(", field("value", $._expression), ")")),
    ),
};
