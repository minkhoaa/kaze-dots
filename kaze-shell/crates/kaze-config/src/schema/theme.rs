use super::Field;

const COLOR_ENTRY: Field = Field::one_of(
    "",
    &[
        Field::string(""),
        Field::table(
            "",
            &[
                Field::string("color"),
                Field::string("color_dark"),
                Field::string("color_light"),
                Field::bool("blend"),
            ],
        ),
    ],
);

const CUSTOM_COLORS: Field = Field::named_table("custom_colors", &[], &COLOR_ENTRY);

const USER_TEMPLATE: Field = Field::table(
    "",
    &[
        Field::bool("enabled"),
        Field::string("input_path"),
        Field::table(
            "input_path_modes",
            &[Field::string("dark"), Field::string("light")],
        ),
        Field::string_or_strings("output_path"),
        Field::string("output_path_dynamic"),
        Field::string("requires_path"),
        Field::string("compare_to"),
        Field::array(
            "colors_to_compare",
            &Field::table("", &[Field::string("name"), Field::string("color")]),
        ),
        Field::string("pre_hook"),
        Field::string("post_hook"),
        Field::string("post_action"),
        Field::int("index"),
        Field::bool("hook_async"),
    ],
);

pub(super) const TEMPLATE_FILE: Field = Field::table("config", &[CUSTOM_COLORS]);

pub(super) const SECTION: Field = Field::table(
    "theme",
    &[
        Field::choices("source", &["builtin", "wallpaper", "community", "custom"]),
        Field::string("builtin"),
        Field::string("community_palette"),
        Field::string("custom_palette"),
        Field::string("wallpaper_scheme"),
        Field::choices("mode", &["dark", "light", "auto"]),
        Field::choices("shell_mode", &["follow", "dark", "light", "auto"]),
        Field::bool("pure_black_dark"),
        Field::choices("terminal_colors", &["palette", "standard"]),
        Field::bool("sync_color_scheme"),
        Field::table(
            "templates",
            &[
                Field::bool("enable_builtin_templates"),
                Field::strings("builtin_ids"),
                Field::bool("enable_community_templates"),
                Field::strings("community_ids"),
                CUSTOM_COLORS,
                Field::named_table("user", &[], &USER_TEMPLATE),
            ],
        ),
    ],
);
