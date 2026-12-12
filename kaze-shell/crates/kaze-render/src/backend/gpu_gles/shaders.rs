use super::loader::{GLint, GLuint, GlesApi};
use super::GpuRenderError;

const COMMON_VS: &str = "attribute vec2 a_pos;\n\
attribute vec2 a_local;\n\
varying vec2 v_local;\n\
void main() {\n\
    v_local = a_local;\n\
    gl_Position = vec4(a_pos, 0.0, 1.0);\n\
}\n";

const RECT_FS: &str = "#ifdef GL_FRAGMENT_PRECISION_HIGH\n\
precision highp float;\n\
#else\n\
precision mediump float;\n\
#endif\n\
varying vec2 v_local;\n\
uniform vec2 u_size;\n\
uniform vec4 u_radii;\n\
uniform vec4 u_concave;\n\
uniform vec4 u_insets;\n\
uniform float u_step;\n\
uniform int u_fill_mode;\n\
uniform vec4 u_fill_color;\n\
uniform vec4 u_grad_c0;\n\
uniform vec4 u_grad_c1;\n\
uniform vec4 u_grad_c2;\n\
uniform vec4 u_grad_c3;\n\
uniform vec4 u_grad_pos;\n\
uniform int u_grad_count;\n\
uniform vec2 u_grad_dir;\n\
uniform vec4 u_border_color;\n\
uniform float u_border_width;\n\
uniform vec4 u_flags;\n\
uniform vec2 u_cutout_enabled;\n\
uniform vec4 u_cutout_rect;\n\
uniform vec4 u_cutout_radii;\n\
uniform vec4 u_cutout_concave;\n\
uniform vec4 u_cutout_insets;\n\
uniform vec4 u_excl_rect;\n\
uniform vec4 u_excl_radii;\n\
uniform vec4 u_excl_concave;\n\
uniform vec4 u_excl_insets;\n\
\n\
float extent_fn(float r, float delta) {\n\
    return sqrt(max(r * r - delta * delta, 0.0));\n\
}\n\
\n\
float rounded_box_sdf(vec2 p, vec2 sz, vec4 radii, vec4 concave, vec4 insets) {\n\
    float min_x = clamp(insets.x, 0.0, sz.x);\n\
    float min_y = clamp(insets.y, 0.0, sz.y);\n\
    float max_x = max(min_x, sz.x - max(insets.z, 0.0));\n\
    float max_y = max(min_y, sz.y - max(insets.w, 0.0));\n\
    float size_x = max(max_x - min_x, 0.0);\n\
    float size_y = max(max_y - min_y, 0.0);\n\
    float limit = max(min(size_x, size_y) * 0.5, 0.0);\n\
    vec4 r = clamp(radii, 0.0, limit);\n\
    if (max(max(concave.x, concave.y), max(concave.z, concave.w)) < 0.5) {\n\
        float cx = p.x - min_x - size_x * 0.5;\n\
        float cy = p.y - min_y - size_y * 0.5;\n\
        float rad = cx < 0.0 ? (cy < 0.0 ? r.x : r.w) : (cy < 0.0 ? r.y : r.z);\n\
        float qx = abs(cx) - (size_x * 0.5 - rad);\n\
        float qy = abs(cy) - (size_y * 0.5 - rad);\n\
        return length(max(vec2(qx, qy), 0.0)) + min(max(qx, qy), 0.0) - rad;\n\
    }\n\
    float x = p.x;\n\
    float y = p.y;\n\
    float x_l = min_x;\n\
    float x_r = max_x;\n\
    float y_t = min_y;\n\
    float y_b = max_y;\n\
    if (r.x > 0.0 && y < min_y + r.x) {\n\
        float e = extent_fn(r.x, clamp(y, min_y, min_y + r.x) - (min_y + r.x));\n\
        x_l = concave.x > 0.5 ? min(x_l, min_x - r.x + e) : max(x_l, min_x + r.x - e);\n\
    }\n\
    if (r.x > 0.0 && x < min_x + r.x) {\n\
        float e = extent_fn(r.x, clamp(x, min_x, min_x + r.x) - (min_x + r.x));\n\
        y_t = concave.x > 0.5 ? min(y_t, min_y - r.x + e) : max(y_t, min_y + r.x - e);\n\
    }\n\
    if (r.y > 0.0 && y < min_y + r.y) {\n\
        float e = extent_fn(r.y, clamp(y, min_y, min_y + r.y) - (min_y + r.y));\n\
        x_r = concave.y > 0.5 ? max(x_r, max_x + r.y - e) : min(x_r, max_x - r.y + e);\n\
    }\n\
    if (r.y > 0.0 && x > max_x - r.y) {\n\
        float e = extent_fn(r.y, clamp(x, max_x - r.y, max_x) - (max_x - r.y));\n\
        y_t = concave.y > 0.5 ? min(y_t, min_y - r.y + e) : max(y_t, min_y + r.y - e);\n\
    }\n\
    if (r.z > 0.0 && y > max_y - r.z) {\n\
        float e = extent_fn(r.z, clamp(y, max_y - r.z, max_y) - (max_y - r.z));\n\
        x_r = concave.z > 0.5 ? max(x_r, max_x + r.z - e) : min(x_r, max_x - r.z + e);\n\
    }\n\
    if (r.z > 0.0 && x > max_x - r.z) {\n\
        float e = extent_fn(r.z, clamp(x, max_x - r.z, max_x) - (max_x - r.z));\n\
        y_b = concave.z > 0.5 ? max(y_b, max_y + r.z - e) : min(y_b, max_y - r.z + e);\n\
    }\n\
    if (r.w > 0.0 && y > max_y - r.w) {\n\
        float e = extent_fn(r.w, clamp(y, max_y - r.w, max_y) - (max_y - r.w));\n\
        x_l = concave.w > 0.5 ? min(x_l, min_x - r.w + e) : max(x_l, min_x + r.w - e);\n\
    }\n\
    if (r.w > 0.0 && x < min_x + r.w) {\n\
        float e = extent_fn(r.w, clamp(x, min_x, min_x + r.w) - (min_x + r.w));\n\
        y_b = concave.w > 0.5 ? max(y_b, max_y + r.w - e) : min(y_b, max_y - r.w + e);\n\
    }\n\
    float d = max(max(x_l - x, x - x_r), max(y_t - y, y - y_b));\n\
    if (concave.x < 0.5 && r.x > 0.0 && x < min_x + r.x && y < min_y + r.x) {\n\
        d = max(max(x - max_x, y - max_y), length(vec2(x - (min_x + r.x), y - (min_y + r.x))) - r.x);\n\
    }\n\
    if (concave.y < 0.5 && r.y > 0.0 && x > max_x - r.y && y < min_y + r.y) {\n\
        d = max(max(min_x - x, y - max_y), length(vec2(x - (max_x - r.y), y - (min_y + r.y))) - r.y);\n\
    }\n\
    if (concave.z < 0.5 && r.z > 0.0 && x > max_x - r.z && y > max_y - r.z) {\n\
        d = max(max(min_x - x, min_y - y), length(vec2(x - (max_x - r.z), y - (max_y - r.z))) - r.z);\n\
    }\n\
    if (concave.w < 0.5 && r.w > 0.0 && x < min_x + r.w && y > max_y - r.w) {\n\
        d = max(max(x - max_x, min_y - y), length(vec2(x - (min_x + r.w), y - (max_y - r.w))) - r.w);\n\
    }\n\
    return max(d, max(max(-p.x, p.x - sz.x), max(-p.y, p.y - sz.y)));\n\
}\n\
\n\
float coverage_fn(float d, float aa, float hard) {\n\
    if (hard > 0.5) {\n\
        return d < 0.0 ? 1.0 : 0.0;\n\
    }\n\
    return clamp(0.5 - d / max(aa, 1.0e-5), 0.0, 1.0);\n\
}\n\
\n\
vec4 eval_grad(float t) {\n\
    if (u_grad_count <= 0) return vec4(0.0);\n\
    if (u_grad_count == 1 || t <= u_grad_pos.x) return u_grad_c0;\n\
    if (t <= u_grad_pos.y) {\n\
        float a = clamp((t - u_grad_pos.x) / max(u_grad_pos.y - u_grad_pos.x, 1.0e-4), 0.0, 1.0);\n\
        return mix(u_grad_c0, u_grad_c1, a);\n\
    }\n\
    if (u_grad_count == 2) return u_grad_c1;\n\
    if (t <= u_grad_pos.z) {\n\
        float a = clamp((t - u_grad_pos.y) / max(u_grad_pos.z - u_grad_pos.y, 1.0e-4), 0.0, 1.0);\n\
        return mix(u_grad_c1, u_grad_c2, a);\n\
    }\n\
    if (u_grad_count == 3) return u_grad_c2;\n\
    if (t <= u_grad_pos.w) {\n\
        float a = clamp((t - u_grad_pos.z) / max(u_grad_pos.w - u_grad_pos.z, 1.0e-4), 0.0, 1.0);\n\
        return mix(u_grad_c2, u_grad_c3, a);\n\
    }\n\
    return u_grad_c3;\n\
}\n\
\n\
void main() {\n\
    float opacity = u_flags.x;\n\
    float softness = u_flags.y;\n\
    float hard = u_flags.z;\n\
    float is_concave = u_flags.w;\n\
    float d = rounded_box_sdf(v_local, u_size, u_radii, u_concave, u_insets);\n\
    float dx = rounded_box_sdf(v_local + vec2(u_step, 0.0), u_size, u_radii, u_concave, u_insets) - d;\n\
    float dy = rounded_box_sdf(v_local + vec2(0.0, u_step), u_size, u_radii, u_concave, u_insets) - d;\n\
    float aa = max(length(vec2(dx, dy)), 1.0e-5);\n\
    float outer = coverage_fn(d, aa, hard);\n\
    vec4 fill = vec4(0.0);\n\
    if (u_fill_mode == 1 || u_fill_mode == 3) {\n\
        fill = u_fill_color;\n\
    } else if (u_fill_mode == 2) {\n\
        float u = clamp(v_local.x / max(u_size.x, 1.0), 0.0, 1.0);\n\
        float v = clamp(v_local.y / max(u_size.y, 1.0), 0.0, 1.0);\n\
        float min_p = min(u_grad_dir.x, 0.0) + min(u_grad_dir.y, 0.0);\n\
        float max_p = max(u_grad_dir.x, 0.0) + max(u_grad_dir.y, 0.0);\n\
        float span = max(max_p - min_p, 1.0e-5);\n\
        float pos = clamp((u * u_grad_dir.x + v * u_grad_dir.y - min_p) / span, 0.0, 1.0);\n\
        fill = eval_grad(pos);\n\
    }\n\
    if (u_fill_mode == 3) {\n\
        outer = 1.0 - outer;\n\
    }\n\
    if (u_cutout_enabled.x > 0.5) {\n\
        float aa_s = max(softness, 0.85);\n\
        float shadow_outer = 1.0 - smoothstep(-aa_s, aa_s, d);\n\
        float cut = rounded_box_sdf(v_local - u_cutout_rect.xy, u_cutout_rect.zw, u_cutout_radii, u_cutout_concave, u_cutout_insets);\n\
        float shadow = shadow_outer * smoothstep(-0.85, 0.85, cut);\n\
        if (u_cutout_enabled.y > 0.5) {\n\
            float ex = rounded_box_sdf(v_local - u_excl_rect.xy, u_excl_rect.zw, u_excl_radii, u_excl_concave, u_excl_insets);\n\
            shadow *= smoothstep(-0.85, 0.85, ex);\n\
        }\n\
        float out_a = clamp(fill.a * shadow * opacity, 0.0, 1.0);\n\
        gl_FragColor = vec4(fill.rgb * out_a, out_a);\n\
        return;\n\
    }\n\
    if (u_border_width > 0.0 && u_border_color.a > 0.0) {\n\
        float inner;\n\
        if (is_concave > 0.5) {\n\
            inner = coverage_fn(d + u_border_width, aa, hard);\n\
        } else {\n\
            vec2 isz = max(u_size - vec2(2.0 * u_border_width), 0.0);\n\
            vec4 ir = max(u_radii - vec4(u_border_width), 0.0);\n\
            vec4 ii = max(u_insets - vec4(u_border_width), 0.0);\n\
            float id = rounded_box_sdf(v_local - vec2(u_border_width), isz, ir, u_concave, ii);\n\
            inner = coverage_fn(id, aa, hard);\n\
        }\n\
        if (fill.a <= 0.0) {\n\
            float out_a = clamp(u_border_color.a * outer * (1.0 - inner) * opacity, 0.0, 1.0);\n\
            gl_FragColor = vec4(u_border_color.rgb * out_a, out_a);\n\
            return;\n\
        }\n\
        float a = u_border_color.a + (fill.a - u_border_color.a) * inner;\n\
        vec3 pm = u_border_color.rgb * u_border_color.a + (fill.rgb * fill.a - u_border_color.rgb * u_border_color.a) * inner;\n\
        vec3 rgb = pm / max(a, 1.0e-7);\n\
        float out_a = clamp(a * outer * opacity, 0.0, 1.0);\n\
        gl_FragColor = vec4(rgb * out_a, out_a);\n\
        return;\n\
    }\n\
    float out_a = clamp(fill.a * outer * opacity, 0.0, 1.0);\n\
    gl_FragColor = vec4(fill.rgb * out_a, out_a);\n\
}\n";

const RING_SPINNER_FS: &str = "#ifdef GL_FRAGMENT_PRECISION_HIGH\n\
precision highp float;\n\
#else\n\
precision mediump float;\n\
#endif\n\
varying vec2 v_local;\n\
uniform int u_mode;\n\
uniform vec4 u_fill_color;\n\
uniform vec4 u_track_color;\n\
uniform vec4 u_params;\n\
uniform float u_opacity;\n\
\n\
void main() {\n\
    const float TAU = 6.28318530718;\n\
    float radius = u_params.x;\n\
    float half_w = u_params.y;\n\
    float extra = u_params.z;\n\
    float aa = max(u_params.w, 1.0e-5);\n\
    if (u_mode == 0) {\n\
        float progress = clamp(extra, 0.0, 1.0);\n\
        float ring = length(v_local);\n\
        float ring_dist = abs(ring - radius);\n\
        float track = 1.0 - smoothstep(-aa, aa, ring_dist - half_w);\n\
        float fill = 0.0;\n\
        if (progress >= 1.0) {\n\
            fill = track;\n\
        } else if (progress > 0.0) {\n\
            float angle = (abs(v_local.x) < 1.0e-6 && abs(v_local.y) < 1.0e-6) ? 0.0 : mod(atan(v_local.x, -v_local.y), TAU);\n\
            float sweep = TAU * progress;\n\
            float arc = angle > sweep ? min(length(vec2(v_local.x, v_local.y + radius)), length(vec2(v_local.x - sin(sweep) * radius, v_local.y + cos(sweep) * radius))) : ring_dist;\n\
            fill = 1.0 - smoothstep(-aa, aa, arc - half_w);\n\
        }\n\
        float fa = fill * u_fill_color.a;\n\
        float ta = track * u_track_color.a * (1.0 - fa);\n\
        float denom = max(fa + ta, 1.0e-7);\n\
        vec3 rgb = (u_fill_color.rgb * fa + u_track_color.rgb * ta) / denom;\n\
        float out_a = clamp((fa + ta) * u_opacity, 0.0, 1.0);\n\
        gl_FragColor = vec4(rgb * out_a, out_a);\n\
        return;\n\
    }\n\
    float sw = extra;\n\
    float trail_len = 3.14159265359 * 1.48;\n\
    float dist = length(v_local);\n\
    float ring = 1.0 - smoothstep(-aa, aa, abs(dist - radius) - sw * 0.5);\n\
    float theta = (abs(v_local.x) < 1.0e-6 && abs(v_local.y) < 1.0e-6) ? 0.0 : atan(v_local.y, v_local.x);\n\
    float travel = mod(-theta + TAU, TAU);\n\
    float ang_aa = aa / max(radius, 1.0);\n\
    float trail = 1.0 - smoothstep(trail_len - ang_aa, trail_len + ang_aa, travel);\n\
    float tp = clamp(1.0 - travel / trail_len, 0.0, 1.0);\n\
    float trail_op = 0.08 + (0.88 - 0.08) * pow(max(tp, 1.0e-6), 0.72);\n\
    float cov = ring * (0.12 + 0.88 * trail * trail_op);\n\
    float hd = length(vec2(v_local.x - radius, v_local.y));\n\
    float head = 1.0 - smoothstep(sw * 0.5 - aa, sw * 0.5 + aa, hd);\n\
    float halo = (1.0 - smoothstep(sw * 0.45, sw * 2.1 + aa, hd)) * 0.24;\n\
    cov = 1.0 - (1.0 - cov) * (1.0 - head);\n\
    cov = 1.0 - (1.0 - cov) * (1.0 - halo);\n\
    float out_a = clamp(clamp(cov, 0.0, 1.0) * u_fill_color.a * u_opacity, 0.0, 1.0);\n\
    float lit = head * 0.14;\n\
    vec3 rgb = u_fill_color.rgb + (vec3(1.0) - u_fill_color.rgb) * lit;\n\
    gl_FragColor = vec4(rgb * out_a, out_a);\n\
}\n";

const IMAGE_FS: &str = "#ifdef GL_FRAGMENT_PRECISION_HIGH\n\
precision highp float;\n\
#else\n\
precision mediump float;\n\
#endif\n\
varying vec2 v_local;\n\
uniform sampler2D u_tex;\n\
uniform vec2 u_size;\n\
uniform vec4 u_uv_xform;\n\
uniform vec4 u_tint;\n\
uniform vec4 u_border_color;\n\
uniform vec4 u_params;\n\
uniform vec4 u_flags;\n\
uniform vec4 u_scrim_c0;\n\
uniform vec4 u_scrim_c1;\n\
uniform vec4 u_scrim_c2;\n\
uniform vec4 u_scrim_c3;\n\
uniform vec4 u_scrim_pos;\n\
uniform int u_scrim_count;\n\
uniform vec2 u_scrim_dir;\n\
\n\
vec4 eval_scrim(float t) {\n\
    if (u_scrim_count <= 0) return vec4(0.0);\n\
    if (u_scrim_count == 1 || t <= u_scrim_pos.x) return u_scrim_c0;\n\
    if (t <= u_scrim_pos.y) {\n\
        float a = clamp((t - u_scrim_pos.x) / max(u_scrim_pos.y - u_scrim_pos.x, 1.0e-4), 0.0, 1.0);\n\
        return mix(u_scrim_c0, u_scrim_c1, a);\n\
    }\n\
    if (u_scrim_count == 2) return u_scrim_c1;\n\
    if (t <= u_scrim_pos.z) {\n\
        float a = clamp((t - u_scrim_pos.y) / max(u_scrim_pos.z - u_scrim_pos.y, 1.0e-4), 0.0, 1.0);\n\
        return mix(u_scrim_c1, u_scrim_c2, a);\n\
    }\n\
    if (u_scrim_count == 3) return u_scrim_c2;\n\
    if (t <= u_scrim_pos.w) {\n\
        float a = clamp((t - u_scrim_pos.z) / max(u_scrim_pos.w - u_scrim_pos.z, 1.0e-4), 0.0, 1.0);\n\
        return mix(u_scrim_c2, u_scrim_c3, a);\n\
    }\n\
    return u_scrim_c3;\n\
}\n\
\n\
void main() {\n\
    float radius = u_params.x;\n\
    float border_w = u_params.y;\n\
    float opacity = u_params.z;\n\
    float saturation = u_params.w;\n\
    float mono = u_flags.x;\n\
    float alpha_mask = u_flags.y;\n\
    float scale = max(u_flags.z, 0.01);\n\
    float has_scrim = u_flags.w;\n\
    vec2 centered = v_local - u_size * 0.5;\n\
    vec2 q = abs(centered) - (u_size * 0.5 - vec2(radius));\n\
    float d = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;\n\
    float aa = radius > 0.0 ? 0.85 : (0.5 / scale);\n\
    float outer = 1.0 - smoothstep(-aa, aa, d);\n\
    vec2 uv = u_uv_xform.xy + (v_local / max(u_size, vec2(1.0))) * u_uv_xform.zw;\n\
    vec4 t = (uv.x >= 0.0 && uv.x <= 1.0 && uv.y >= 0.0 && uv.y <= 1.0) ? texture2D(u_tex, uv) : vec4(0.0);\n\
    vec4 fill;\n\
    if (mono > 0.5) {\n\
        float cov = alpha_mask > 0.5 ? t.a : (t.r * 0.299 + t.g * 0.587 + t.b * 0.114) * t.a;\n\
        fill = vec4(u_tint.rgb, cov * u_tint.a);\n\
    } else {\n\
        vec3 rgb = t.rgb;\n\
        if (abs(saturation - 1.0) > 1.0e-4) {\n\
            float lum = rgb.r * 0.2126 + rgb.g * 0.7152 + rgb.b * 0.0722;\n\
            rgb = clamp(vec3(lum) + (rgb - vec3(lum)) * saturation, 0.0, 1.0);\n\
        }\n\
        fill = clamp(vec4(rgb, t.a) * u_tint, 0.0, 1.0);\n\
    }\n\
    if (has_scrim > 0.5) {\n\
        float u = clamp(v_local.x / max(u_size.x, 1.0), 0.0, 1.0);\n\
        float v = clamp(v_local.y / max(u_size.y, 1.0), 0.0, 1.0);\n\
        float min_p = min(u_scrim_dir.x, 0.0) + min(u_scrim_dir.y, 0.0);\n\
        float max_p = max(u_scrim_dir.x, 0.0) + max(u_scrim_dir.y, 0.0);\n\
        float span = max(max_p - min_p, 1.0e-5);\n\
        float pos = clamp((u * u_scrim_dir.x + v * u_scrim_dir.y - min_p) / span, 0.0, 1.0);\n\
        vec4 sc = eval_scrim(pos);\n\
        float sa = clamp(sc.a, 0.0, 1.0);\n\
        fill.rgb = fill.rgb * (1.0 - sa) + sc.rgb * sa;\n\
    }\n\
    fill.a *= opacity;\n\
    float inner = 1.0;\n\
    if (border_w > 0.0) {\n\
        float ir = max(radius - border_w, 0.0);\n\
        vec2 ih = max(u_size * 0.5 - vec2(border_w), 0.0);\n\
        vec2 iq = abs(centered) - (ih - vec2(ir));\n\
        float id = length(max(iq, 0.0)) + min(max(iq.x, iq.y), 0.0) - ir;\n\
        inner = 1.0 - smoothstep(-0.85, 0.85, id);\n\
    }\n\
    if (border_w > 0.0 && u_border_color.a > 0.0) {\n\
        float ba = u_border_color.a * opacity;\n\
        float a = ba + (fill.a - ba) * inner;\n\
        vec3 pm = u_border_color.rgb * ba + (fill.rgb * fill.a - u_border_color.rgb * ba) * inner;\n\
        vec3 rgb = pm / max(a, 1.0e-7);\n\
        float out_a = clamp(a * outer, 0.0, 1.0);\n\
        gl_FragColor = vec4(rgb * out_a, out_a);\n\
        return;\n\
    }\n\
    float out_a = clamp(fill.a * outer, 0.0, 1.0);\n\
    gl_FragColor = vec4(fill.rgb * out_a, out_a);\n\
}\n";

const GLYPH_FS: &str = "#ifdef GL_FRAGMENT_PRECISION_HIGH\n\
precision highp float;\n\
#else\n\
precision mediump float;\n\
#endif\n\
varying vec2 v_local;\n\
uniform sampler2D u_tex;\n\
uniform vec4 u_color;\n\
uniform float u_is_rgba;\n\
uniform sampler2D u_reveal;\n\
uniform vec2 u_edges;\n\
void main() {\n\
    vec4 s = texture2D(u_tex, v_local);\n\
    if (u_is_rgba > 0.5) {\n\
        float alpha = u_color.a;\n\
        if (u_edges.y > u_edges.x) {\n\
            float rank = texture2D(u_reveal, vec2(v_local.x, 1.0 - v_local.y)).r;\n\
            alpha *= 1.0 - smoothstep(u_edges.x, u_edges.y, rank);\n\
        }\n\
        gl_FragColor = s * alpha;\n\
    } else {\n\
        gl_FragColor = u_color * s.a;\n\
    }\n\
}\n";

const BLUR_FS: &str = "#ifdef GL_FRAGMENT_PRECISION_HIGH\n\
precision highp float;\n\
#else\n\
precision mediump float;\n\
#endif\n\
varying vec2 v_local;\n\
uniform sampler2D u_tex;\n\
uniform vec2 u_dir;\n\
uniform float u_radius;\n\
uniform float u_sigma;\n\
void main() {\n\
    vec4 sum = texture2D(u_tex, v_local);\n\
    float total = 1.0;\n\
    float denom = 2.0 * max(u_sigma * u_sigma, 1.0e-8);\n\
    for (int i = 1; i <= 20; i++) {\n\
        float fi = float(i);\n\
        if (fi > u_radius) {\n\
            break;\n\
        }\n\
        float w = exp(-(fi * fi) / denom);\n\
        vec2 off = u_dir * fi;\n\
        sum += (texture2D(u_tex, v_local + off) + texture2D(u_tex, v_local - off)) * w;\n\
        total += 2.0 * w;\n\
    }\n\
    gl_FragColor = sum / max(total, 1.0e-6);\n\
}\n";

pub struct RectProgram {
    pub program: GLuint,
    pub a_pos: GLint,
    pub a_local: GLint,
    pub u_size: GLint,
    pub u_radii: GLint,
    pub u_concave: GLint,
    pub u_insets: GLint,
    pub u_step: GLint,
    pub u_fill_mode: GLint,
    pub u_fill_color: GLint,
    pub u_grad_c0: GLint,
    pub u_grad_c1: GLint,
    pub u_grad_c2: GLint,
    pub u_grad_c3: GLint,
    pub u_grad_pos: GLint,
    pub u_grad_count: GLint,
    pub u_grad_dir: GLint,
    pub u_border_color: GLint,
    pub u_border_width: GLint,
    pub u_flags: GLint,
    pub u_cutout_enabled: GLint,
    pub u_cutout_rect: GLint,
    pub u_cutout_radii: GLint,
    pub u_cutout_concave: GLint,
    pub u_cutout_insets: GLint,
    pub u_excl_rect: GLint,
    pub u_excl_radii: GLint,
    pub u_excl_concave: GLint,
    pub u_excl_insets: GLint,
}

pub struct RingSpinnerProgram {
    pub program: GLuint,
    pub a_pos: GLint,
    pub a_local: GLint,
    pub u_mode: GLint,
    pub u_fill_color: GLint,
    pub u_track_color: GLint,
    pub u_params: GLint,
    pub u_opacity: GLint,
}

pub struct ImageProgram {
    pub program: GLuint,
    pub a_pos: GLint,
    pub a_local: GLint,
    pub u_tex: GLint,
    pub u_size: GLint,
    pub u_uv_xform: GLint,
    pub u_tint: GLint,
    pub u_border_color: GLint,
    pub u_params: GLint,
    pub u_flags: GLint,
    pub u_scrim_c0: GLint,
    pub u_scrim_c1: GLint,
    pub u_scrim_c2: GLint,
    pub u_scrim_c3: GLint,
    pub u_scrim_pos: GLint,
    pub u_scrim_count: GLint,
    pub u_scrim_dir: GLint,
}

pub struct GlyphProgram {
    pub program: GLuint,
    pub a_pos: GLint,
    pub a_local: GLint,
    pub u_tex: GLint,
    pub u_color: GLint,
    pub u_is_rgba: GLint,
    pub u_edges: GLint,
    pub u_reveal: GLint,
}

pub struct BlurProgram {
    pub program: GLuint,
    pub a_pos: GLint,
    pub a_local: GLint,
    pub u_tex: GLint,
    pub u_dir: GLint,
    pub u_radius: GLint,
    pub u_sigma: GLint,
}

pub struct ShaderSet {
    pub rect: RectProgram,
    pub ring_spinner: RingSpinnerProgram,
    pub image: ImageProgram,
    pub glyph: GlyphProgram,
    pub blur: BlurProgram,
}

impl ShaderSet {
    pub fn compile(gl: &GlesApi) -> Result<Self, GpuRenderError> {
        let rect_prog = gl.link_program(COMMON_VS, RECT_FS)?;
        let ring_prog = match gl.link_program(COMMON_VS, RING_SPINNER_FS) {
            Ok(p) => p,
            Err(err) => {
                unsafe {
                    (gl.delete_program)(rect_prog);
                }
                return Err(err);
            }
        };
        let image_prog = match gl.link_program(COMMON_VS, IMAGE_FS) {
            Ok(p) => p,
            Err(err) => {
                unsafe {
                    (gl.delete_program)(rect_prog);
                    (gl.delete_program)(ring_prog);
                }
                return Err(err);
            }
        };
        let glyph_prog = match gl.link_program(COMMON_VS, GLYPH_FS) {
            Ok(p) => p,
            Err(err) => {
                unsafe {
                    (gl.delete_program)(rect_prog);
                    (gl.delete_program)(ring_prog);
                    (gl.delete_program)(image_prog);
                }
                return Err(err);
            }
        };
        let blur_prog = match gl.link_program(COMMON_VS, BLUR_FS) {
            Ok(p) => p,
            Err(err) => {
                unsafe {
                    (gl.delete_program)(rect_prog);
                    (gl.delete_program)(ring_prog);
                    (gl.delete_program)(image_prog);
                    (gl.delete_program)(glyph_prog);
                }
                return Err(err);
            }
        };
        Ok(Self {
            rect: RectProgram {
                program: rect_prog,
                a_pos: gl.attrib(rect_prog, c"a_pos"),
                a_local: gl.attrib(rect_prog, c"a_local"),
                u_size: gl.uniform(rect_prog, c"u_size"),
                u_radii: gl.uniform(rect_prog, c"u_radii"),
                u_concave: gl.uniform(rect_prog, c"u_concave"),
                u_insets: gl.uniform(rect_prog, c"u_insets"),
                u_step: gl.uniform(rect_prog, c"u_step"),
                u_fill_mode: gl.uniform(rect_prog, c"u_fill_mode"),
                u_fill_color: gl.uniform(rect_prog, c"u_fill_color"),
                u_grad_c0: gl.uniform(rect_prog, c"u_grad_c0"),
                u_grad_c1: gl.uniform(rect_prog, c"u_grad_c1"),
                u_grad_c2: gl.uniform(rect_prog, c"u_grad_c2"),
                u_grad_c3: gl.uniform(rect_prog, c"u_grad_c3"),
                u_grad_pos: gl.uniform(rect_prog, c"u_grad_pos"),
                u_grad_count: gl.uniform(rect_prog, c"u_grad_count"),
                u_grad_dir: gl.uniform(rect_prog, c"u_grad_dir"),
                u_border_color: gl.uniform(rect_prog, c"u_border_color"),
                u_border_width: gl.uniform(rect_prog, c"u_border_width"),
                u_flags: gl.uniform(rect_prog, c"u_flags"),
                u_cutout_enabled: gl.uniform(rect_prog, c"u_cutout_enabled"),
                u_cutout_rect: gl.uniform(rect_prog, c"u_cutout_rect"),
                u_cutout_radii: gl.uniform(rect_prog, c"u_cutout_radii"),
                u_cutout_concave: gl.uniform(rect_prog, c"u_cutout_concave"),
                u_cutout_insets: gl.uniform(rect_prog, c"u_cutout_insets"),
                u_excl_rect: gl.uniform(rect_prog, c"u_excl_rect"),
                u_excl_radii: gl.uniform(rect_prog, c"u_excl_radii"),
                u_excl_concave: gl.uniform(rect_prog, c"u_excl_concave"),
                u_excl_insets: gl.uniform(rect_prog, c"u_excl_insets"),
            },
            ring_spinner: RingSpinnerProgram {
                program: ring_prog,
                a_pos: gl.attrib(ring_prog, c"a_pos"),
                a_local: gl.attrib(ring_prog, c"a_local"),
                u_mode: gl.uniform(ring_prog, c"u_mode"),
                u_fill_color: gl.uniform(ring_prog, c"u_fill_color"),
                u_track_color: gl.uniform(ring_prog, c"u_track_color"),
                u_params: gl.uniform(ring_prog, c"u_params"),
                u_opacity: gl.uniform(ring_prog, c"u_opacity"),
            },
            image: ImageProgram {
                program: image_prog,
                a_pos: gl.attrib(image_prog, c"a_pos"),
                a_local: gl.attrib(image_prog, c"a_local"),
                u_tex: gl.uniform(image_prog, c"u_tex"),
                u_size: gl.uniform(image_prog, c"u_size"),
                u_uv_xform: gl.uniform(image_prog, c"u_uv_xform"),
                u_tint: gl.uniform(image_prog, c"u_tint"),
                u_border_color: gl.uniform(image_prog, c"u_border_color"),
                u_params: gl.uniform(image_prog, c"u_params"),
                u_flags: gl.uniform(image_prog, c"u_flags"),
                u_scrim_c0: gl.uniform(image_prog, c"u_scrim_c0"),
                u_scrim_c1: gl.uniform(image_prog, c"u_scrim_c1"),
                u_scrim_c2: gl.uniform(image_prog, c"u_scrim_c2"),
                u_scrim_c3: gl.uniform(image_prog, c"u_scrim_c3"),
                u_scrim_pos: gl.uniform(image_prog, c"u_scrim_pos"),
                u_scrim_count: gl.uniform(image_prog, c"u_scrim_count"),
                u_scrim_dir: gl.uniform(image_prog, c"u_scrim_dir"),
            },
            glyph: GlyphProgram {
                program: glyph_prog,
                a_pos: gl.attrib(glyph_prog, c"a_pos"),
                a_local: gl.attrib(glyph_prog, c"a_local"),
                u_tex: gl.uniform(glyph_prog, c"u_tex"),
                u_color: gl.uniform(glyph_prog, c"u_color"),
                u_is_rgba: gl.uniform(glyph_prog, c"u_is_rgba"),
                u_edges: gl.uniform(glyph_prog, c"u_edges"),
                u_reveal: gl.uniform(glyph_prog, c"u_reveal"),
            },
            blur: BlurProgram {
                program: blur_prog,
                a_pos: gl.attrib(blur_prog, c"a_pos"),
                a_local: gl.attrib(blur_prog, c"a_local"),
                u_tex: gl.uniform(blur_prog, c"u_tex"),
                u_dir: gl.uniform(blur_prog, c"u_dir"),
                u_radius: gl.uniform(blur_prog, c"u_radius"),
                u_sigma: gl.uniform(blur_prog, c"u_sigma"),
            },
        })
    }

    pub fn destroy(&mut self, gl: &GlesApi) {
        for prog in [
            &mut self.rect.program,
            &mut self.ring_spinner.program,
            &mut self.image.program,
            &mut self.glyph.program,
            &mut self.blur.program,
        ] {
            if *prog != 0 {
                unsafe {
                    (gl.delete_program)(*prog);
                }
                *prog = 0;
            }
        }
    }
}
