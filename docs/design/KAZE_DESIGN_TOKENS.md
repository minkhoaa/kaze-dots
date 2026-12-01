# Kaze Design Tokens

Bản đặc tả Kaze Design System (KDS). Các giá trị dưới đây là mặc định dùng trong triển khai. Đối chiếu số đo tham chiếu và đề xuất ban đầu trong [Research benchmark](RESEARCH_BENCHMARK.md) và các điểm chuyển đổi trong [UI audit và migration](UI_AUDIT_AND_MIGRATION.md).

## 1. Primitive tokens

### Màu và độ trong

Mỗi ô màu định nghĩa `L / C / h` trong OKLCH và kết quả sRGB 8-bit để so ảnh. Ô alias lấy nguyên giá trị của token được trỏ tới. `L` và `C` dùng thang 0–1, `h` tính theo độ. Ánh xạ gamut giữ nguyên L/h, giảm C bằng 16 bước chia đôi để cả ba kênh sRGB tuyến tính nằm trong [0, 1], sau đó lượng tử hóa gần nhất. So tương phản trên màu sRGB đã lượng tử và composite. [Chuyển đổi Oklab và OKLCH](https://www.w3.org/TR/css-color-4/#ok-lab)

| Primitive | Dark | Light |
| --- | --- | --- |
| `surface_0` | .145 / .008 / 255 · `#080A0D` | .935 / .008 / 255 · `#E6EAEF` |
| `surface_1` | .172 / .008 / 255 · `#0E1013` | .945 / .008 / 255 · `#E9EDF2` |
| `surface_2` | .198 / .008 / 255 · `#131619` | .955 / .007 / 255 · `#EDF0F5` |
| `surface_3` | .225 / .008 / 255 · `#191C20` | .965 / .006 / 255 · `#F1F4F7` |
| `surface_4` | .252 / .008 / 255 · `#202226` | .976 / .005 / 255 · `#F5F7FA` |
| `surface_5` | .278 / .008 / 255 · `#26292C` | .986 / .003 / 255 · `#F9FAFC` |
| `surface_6` | .305 / .008 / 255 · `#2C2F33` | .995 / .001 / 255 · `#FDFDFE` |
| `field_recess` | `surface_0` | .905 / .009 / 255 · `#DCE0E6` |
| `track_recess` | `surface_0` | .875 / .010 / 255 · `#D1D6DC` |
| `ink_1` | .950 / .006 / 255 · `#ECEFF2` | .240 / .010 / 255 · `#1C2024` |
| `ink_2` | .820 / .008 / 255 · `#C1C4C9` | .320 / .012 / 255 · `#2F3339` |
| `ink_3` | .720 / .008 / 255 · `#A1A5AA` | .420 / .012 / 255 · `#494D54` |
| `ink_inactive` | .570 / .008 / 255 · `#74787C` | .530 / .010 / 255 · `#686C72` |
| `ink_edge` | .670 / .008 / 255 · `#92959A` | .480 / .010 / 255 · `#5A5E63` |
| `ink_on_dark` | .965 / .004 / 255 · `#F2F4F6` | .965 / .004 / 255 · `#F2F4F6` |
| `ink_on_light` | .155 / .006 / 255 · `#0A0C0F` | .155 / .006 / 255 · `#0A0C0F` |
| `accent_ink` | .825 / .080 / 255 · `#A3C9F9` | .445 / .092 / 255 · `#2E5586` |
| `accent_fill` | .700 / .095 / 255 · `#76A1D9` | .465 / .098 / 255 · `#315B8F` |
| `info_ink` | .825 / .075 / 240 · `#99CDF2` | .440 / .080 / 240 · `#22587A` |
| `info_fill` | .695 / .085 / 240 · `#6AA4CD` | .455 / .092 / 240 · `#195C84` |
| `success_ink` | .803 / .095 / 158 · `#89D2A7` | .445 / .095 / 158 · `#15633F` |
| `success_fill` | .675 / .105 / 158 · `#59AA7E` | .465 / .101 / 158 · `#146A43` |
| `warning_ink` | .815 / .105 / 81 · `#E5BC71` | .475 / .105 / 75 · `#7D5200` |
| `warning_fill` | .705 / .115 / 81 · `#C49843` | .830 / .126 / 80 · `#F2BE61` |
| `danger_ink` | .755 / .138 / 30 · `#FB8C7A` | .453 / .135 / 28 · `#922F28` |
| `danger_fill` | .667 / .151 / 29 · `#E26B5C` | .445 / .146 / 28 · `#942720` |

Dark tăng L từng bậc .026–.027 với C = .008. Light tăng L .009–.011, từ .935 đến .995. Light đặt rãnh input và track thấp hơn ngay cả nền `surface_0` lần lượt .030 và .060 theo L.

Các đầu mút dùng trong công thức là `white = #FFFFFF`, `black = #000000`, `clear = #00000000`, `opaque = 1.00`. Thang alpha `alpha_04 / 06 / 08 / 12 / 16 / 24 / 40 / 65 / 88` tương ứng `.04 / .06 / .08 / .12 / .16 / .24 / .40 / .65 / .88`. `opacity.blur_min = .92` là giới hạn riêng cho vỏ panel có compositor blur.

**Wallpaper và theme.** Dùng seed từ đường dẫn palette hiện có khi wallpaper, theme hoặc mode thay đổi. Khi `C_seed < .020` hoặc thiếu seed hợp lệ, dùng bảng mặc định. Giữ hue seed cho hai role accent và dùng `gain = .65` với wallpaper, `1.0` với theme tĩnh. Tính `C_accent_ink = clamp(gain × C_seed, .045, max_chroma)` và `C_accent_fill = clamp(gain × C_seed + .010, .045, max_chroma)`, với `max_chroma = .100` mặc định. Mỗi role giữ L riêng theo mode. Nền trung tính giữ L và thứ tự, dịch hue 15% về phía seed theo cung ngắn nhất, tối đa ±12°. Giữ C từ bảng cho từng bậc, chỉ giảm thêm nếu cần giữ gamut hoặc tương phản. Màu trạng thái giữ hue riêng của từng ink/fill. Ảnh nền, app icon và pixel người dùng lấy mẫu có đường dữ liệu riêng. Chiếu bảng màu vào snapshot tại điểm đổi theme, giữ hợp đồng theme export. [Material palette hiện tại](../../kaze-shell/crates/kaze-core/src/theme/material.rs)

### Khoảng cách và hình

| Nhóm | Giá trị primitive, theo logical px trừ dòng có đơn vị khác |
| --- | --- |
| `space.n` | `0, 2, 4, 6, 8, 10, 12, 16, 20, 24, 32, 40`. Bước 2 cho icon, baseline và viền. Bước 4 cho layout chính. |
| `radius.none / xs / sm / md / lg / xl / pill` | `0 / 4 / 8 / 12 / 16 / 24 / min(w,h)/2` |
| `size.target_xs / sm / md / lg / xl` | `24 / 32 / 36 / 40 / 44` |
| `size.icon_12 / 14 / 16 / 18 / 20 / 24` | `12 / 14 / 16 / 18 / 20 / 24` |
| `size.media_32 / media_40` | `32 / 40` cho ảnh app, thumbnail và logomark. |
| `line.none / hairline / focus` | `0 / 1 / 2` device px |
| `line.graph / annotation` | `1.5` logical px cho đồ thị compact, `2` source px cho mức bút annotation mặc định |
| `metric.focus_gap / track / thumb / dot / scroll` | `2 / 4 / 12 / 4 / 4` logical px. Thumb và scrollbar có hit rect riêng. |
| `metric.hover_dl / pressed_dl` | `.020 / .035` theo OKLCH, tăng L trong Dark và giảm L trong Light. |

Hai contour lồng cùng góc dùng `r_inner = max(0, r_outer - padding)`, tính riêng từng góc với khoảng inset thực tại góc đó. Chuẩn hóa mọi radius theo cạnh ngắn và giới hạn tổng hai radius trên từng cạnh trước khi tạo path. Với component độc lập trong luồng, lấy radius của component. Nếu contour của nó chia sẻ góc với vỏ, dùng radius đồng tâm tại góc đó. State giữ cùng kích thước và silhouette. Dùng cung tròn chuẩn cho mọi control và card. Tạo path cubic cố định cho tai lõm của Island notch, nối tiếp tuyến vào mép thẳng và cung đáy. Floating pill dùng cung tròn chuẩn. Smooth corner mới chỉ được cân nhắc ở vỏ Island nếu chứng minh chất lượng ở bốn scale và không phát sinh mask toàn surface.

### Typography

Dùng sans UI từ chuỗi face hiện có và giữ config font tương thích. Tracking tính theo logical px và áp dụng giữa các cụm glyph. Bảng này xác định chiều cao line box, không dùng chiều cao hit box làm line height.

| Role | `size_px` | `line_height` | `weight` | `letter_spacing` | `tabular_nums` |
| --- | ---: | ---: | ---: | ---: | --- |
| `display_xl` | 64 | 72 | 500 | 0 | có |
| `display_sm` | 32 | 40 | 500 | 0 | có |
| `title_lg` | 20 | 28 | 600 | −.20 | không |
| `title_md` | 16 | 24 | 600 | −.10 | không |
| `body_md` | 14 | 20 | 500 | 0 | không |
| `label_md` | 13 | 18 | 500 | 0 | không |
| `label_sm` | 12 | 16 | 500 | 0 | không |
| `caption` | 11 | 16 | 500 | .10 | không |
| `micro` | 10 | 12 | 500 | .15 | không |
| `mono_tabular` | 12 | 16 | 500 | 0 | có |

Với CaskaydiaCove tĩnh, số tabular ở weight 500 dùng face SemiBold có sẵn. Đường ASCII và Unicode tra cùng họ font.

Tính baseline từ font metrics `top + (line_height - ascent - descent)/2 + ascent`, với ascent và descent là độ dài dương. Hàng lặp dùng chung baseline. Canh giữa tâm quang học của hộp mực icon theo tâm cap-height của nhãn Latin `baseline - cap_height/2`. Khi script thiếu cap-height phù hợp, dùng tâm run đã shape. Token nudge cho từng glyph ở §4 quyết định tinh chỉnh cuối. Leading nằm ngoài thân chữ. Dành trước bề rộng chuỗi trạng thái dài nhất bằng chính đường đo sẽ vẽ. Dùng số tabular cho đồng hồ/giây, ngày dạng số, %, timer, băng thông, nhiệt độ và cột giá trị. Dấu phân cách và đơn vị dùng bề rộng đã đo cố định theo format. Giữ chữ tiêu đề một dòng ở cạnh và row compact, nội dung toast tối đa hai dòng trong chế độ collapsed, mở rộng theo khả năng sẵn có. Ưu tiên tiêu đề rồi hành động chính, cấp phần còn lại cho metadata. Ellipsis ở biên grapheme tại visual end, theo hướng văn bản, và dùng cùng phép đo với paint. Giữ Unicode, BiDi, shaping và fallback font trên đường rich.

### Chuyển động

Khối lượng 1. `stiffness` theo s⁻², `damping` theo s⁻¹. Hai cột epsilon là cặp vị trí và vận tốc theo đơn vị giá trị, rồi đơn vị/giây. Fade theo thời lượng mục tiêu ms độc lập với spring vị trí, dùng easing `t²(3−2t)`.

| Token | Stiffness | Damping | Epsilon chuẩn hóa | Epsilon vị trí | Fade vào / ra (ms) | Dùng cho |
| --- | ---: | ---: | --- | --- | --- | --- |
| `spring_micro` | 520 | 46 | .004 / .015 | .25 / .50 | 80 / 60 | Hover, nhấn, switch, focus |
| `spring_snappy` | 360 | 34 | .004 / .015 | .25 / .50 | 120 / 90 | OSD, popover, tooltip, toast |
| `spring_fluid` | 260 | 28 | .004 / .015 | .25 / .50 | 160 / 120 | Island, Dock, CC, revealer |
| `spring_gentle` | 220 | 30 | .004 / .015 | .25 / .50 | 180 / 140 | Trang và reflow layout |

Mỗi frame tiến tối đa 33 ms với bốn substep theo solver hiện tại. Snap khi cả hai epsilon đạt. Opacity, clip và hình học hội tụ độc lập. Focus keyboard hiện ngay khi focus chuyển. Hook reduced motion đặt vị trí và opacity đến đích trên cùng frame. Pointer và hit map bám cùng geometry, thả keyboard/pointer/IME ngay khi bắt đầu đóng. Duy trì đường đóng tức thì ở lock handoff và ranh giới xác thực. Dừng callback khi đã tĩnh, chỉ nhận thay đổi dữ liệu từ nguồn đã đăng ký. [Spring và presence hiện tại](../../kaze-shell/crates/kaze-core/src/anim.rs)

## 2. Semantic tokens và preset

| Namespace | Ánh xạ |
| --- | --- |
| `bg.base / bar / panel / card / popover / modal / top` | `surface_0 / 1 / 2 / 3 / 4 / 5 / 6` |
| `bg.inset / track / scrim / image_well` | `field_recess / track_recess / black × alpha_40 / surface_1`. Inset và track nằm dưới `bg.bar` trong cả hai mode. |
| `fg.primary / secondary / muted / disabled` | `ink_1 / ink_2 / ink_3 / ink_inactive` |
| `fg.on_dark / on_light` | `ink_on_dark / ink_on_light`, foreground theo độ sáng của fill. |
| `border.decorative / divider / control` | Dark `white`, Light `black`. Dùng `alpha_12` cho decorative, `alpha_16` cho divider và hairline của control ở Rest. |
| `border.control_emphasis / focus` | `ink_edge / accent.focus`, resolve trên nền kề. Viền control đậm xuất hiện khi Hover/Pressed, khi input cần đường ranh rõ và dưới `high_contrast`. Khi focus, ring riêng là dấu hiệu chính. |
| `border.specular.{level_1,level_2,level_3}` | Dark `white × alpha_04 / 06 / 08`, Light `clear`. Mép trên thay thế đoạn viền trên tương ứng, composite một lần lên fill. |
| `accent.ink / mark / fill / on_fill / focus / tint` | `accent_ink` cho ink/mark/focus, `accent_fill` cho nền solid, `accent_ink × alpha_08` cho tint. On-fill mặc định dùng `fg.on_light` ở Dark và `fg.on_dark` ở Light. |
| `state.{info,success,warning,danger}.{ink,mark,fill,on_fill,tint}` | Mỗi role lấy ink/mark từ `<state>_ink`, solid từ `<state>_fill`, tint từ `<state>_ink × alpha_08`. On-fill dùng cùng quy tắc với accent, riêng Light warning dùng `fg.on_light` trên nền hổ phách. Chọn một on-fill cho cả Rest/Hover/Pressed. Trạng thái luôn có dấu trực tiếp bằng chữ, icon hoặc vị trí. |
| `data.line / fill / axis / marker` | `accent.mark / accent.mark × alpha_16 / border.divider / fg.primary`. Series bổ sung dùng `state.*.mark` kèm hình marker hoặc nhãn khác nhau. |
| `text.caret / selection / preedit / placeholder` | `fg.primary / accent.tint / accent.mark / fg.muted`. Selection có foreground resolve trên tint, preedit thêm gạch dưới hairline và caret rõ. |
| `capture.chrome / crop_scrim / selection_fill / guides / handle` | `bg.modal / black × alpha_65 / white × alpha_08 / fg.primary / accent.mark`. Trên pixel tuỳ ý, guide và handle có viền đối cực trắng/đen. |
| `canvas.edit_scrim / grid / selection` | `bg.scrim / border.divider / accent.tint`. Vạch snap và handle dùng `capture.guides/handle`. Guide cần thao tác dùng cue đối cực theo nền. |
| `media.brand_saturation` | Dock và Launcher .88, tray ảnh full-color 1.00, SNI symbolic tô role tự nhiên. |

### Elevation và composite

| Token | Fill | Viền ngoài | Specular | Nền và blur |
| --- | --- | --- | --- | --- |
| `level_0` | `bg.base` hoặc `bg.bar` | `line.none` hoặc `border.divider` ở đường phân khu | 0 | 1.00, compositor blur off |
| `level_1` | `bg.panel` cho vỏ, `bg.card` cho raised control | `border.decorative` cho vỏ, `border.control` cho control tonal | Dark 4% trên vỏ nhô | 1.00 |
| `level_2` | `bg.popover` | `line.hairline` với `border.decorative` | Dark 6% | 1.00, Island blur opt-in .92 khi cặp màu qua gate |
| `level_3` | `bg.modal` với `bg.scrim` khi surface hiện có che nền | `line.hairline` với `border.decorative` | Dark 8% | 1.00 cho khối nội dung; compositor blur off |

`bg.top` dành cho lớp nhỏ cao hơn như tooltip trên popover. Không sinh CPU blur cho vỏ hoặc mỗi app icon. Hiệu ứng blur/pixelate của trình sửa ảnh vẫn làm việc trên dữ liệu ảnh theo thao tác hiện có. Transparency chỉ ở chrome opt-in đã có compositor support. Khi có opacity cài đặt sẵn, resolve theo thứ tự ở §5 và kiểm tra composite cực biên. Nội dung đặt trực tiếp trên hình nền hoặc preview đi vào title plate đặc `bg.modal` khi thiếu nền đã biết. Lock/greeter giữ wallpaper và scrim, auth card đặc. Chữ đồng hồ trên wallpaper có vùng backing tonal đủ bao cả chữ khi scrim không thể bảo đảm tương phản.

Dock dùng `.88` cho `icon_saturation` mặc định và đọc giá trị được đặt rõ trong cấu hình. `dock.icon_shadow` vẫn được đọc để tương thích cấu hình cũ. Renderer KDS bỏ bóng blur CPU theo từng icon app.

### Kiểm chứng OKLCH và tương phản

Tính WCAG bằng `(Ymax + .05) / (Ymin + .05)` sau khi gamut-map, chuyển sRGB 8-bit, composite source-over với alpha dạng float và làm tròn kênh RGB sau mỗi bước. Bảng lấy cực tiểu trên các nền đặc mặc định, gồm bảy bậc cùng `bg.inset` và `bg.track`. Với tonal state, áp ΔL `0/.020/.035` theo mode rồi blend ink của accent hoặc từng state ở `0/.08`. Với solid, lấy fill từng role và blend on-fill ở `0/.08/.12`. Số dưới đây là kiểm chứng bảng màu trước các điều chỉnh của resolver và trước compositing với wallpaper. [WCAG 2.2](https://www.w3.org/TR/WCAG22/) · [Non-text Contrast](https://www.w3.org/WAI/WCAG22/Understanding/non-text-contrast.html)

| Cặp hoặc nhóm được kiểm | Dark | Light |
| --- | ---: | ---: |
| `fg.primary` trên nền đặc mặc định | 11.65:1 | 11.21:1 |
| `fg.secondary` trên nền đặc mặc định | 7.69:1 | 8.69:1 |
| `fg.muted` trên nền đặc mặc định | 5.43:1 | 5.81:1 |
| `accent.ink` và bốn `state.*.ink` trên nền đặc mặc định | 5.85:1 | 4.67:1 |
| `fg.secondary` trên tonal state trước resolve | 5.63:1 | 6.98:1 |
| `fg.muted` trên tonal state trước resolve | 3.97:1 | 4.66:1 |
| `accent.ink` và bốn `state.*.ink` trên tonal state trước resolve | 4.28:1 | 3.75:1 |
| `border.control_emphasis` trên tonal state trước resolve | 3.28:1 | 3.59:1 |
| `on_fill` trên accent và state solid qua Rest/Hover/Pressed | 4.90:1 | 4.65:1 |

Chữ hoạt động, kể cả metadata, phải đạt 4.5:1. Icon, focus, dấu trạng thái và biên cần nhận diện phải đạt 3:1 với nền kề. Đo hairline Rest trên bảy bậc cho cực đại 1.67:1 Dark và 1.45:1 Light. Đây là viền trang trí. Dấu nhận diện ở Rest đến từ label, glyph, thumb, range fill hoặc marker tương phản. Với slider hay toggle kiểm cả giá trị 0 và Off. Track có đầu mút nhận diện riêng khi cần hiểu phạm vi. Với warning solid Light, label hoặc glyph dùng on-fill đậm để nhận diện control và trạng thái.

Resolver kiểm ngưỡng trên giá trị chưa làm tròn tỷ lệ. Giữ `ink_3` tại L=.720 trong Dark khi đạt. Nếu một tonal state làm phần chữ thiếu tương phản, tăng độ sáng ink trong Dark hoặc giảm trong Light theo bước .005 đến ứng viên đầu tiên đạt, giữ hue và giảm C nếu cần. Với muted, ưu tiên ứng viên trong khoảng từ `fg.muted` tới `fg.secondary` để giữ phân cấp. Trên 270 tổ hợp tonal mỗi mode trong bảng, mô phỏng bước này cho cực tiểu giữa muted và ink trạng thái là 4.5026:1 Dark và 4.5004:1 Light. Sau đó thử ink cực trắng/đen hoặc dùng backing đặc nếu không có cặp hợp lệ cho toàn vùng. Kiểm nền translucent với underlay đen và trắng, cùng các cặp kề giữa track, thumb, range fill và focus. Halo 1 device px đối cực giữ tương phản tại phần thumb hoặc ring tiếp giáp nền có màu. Khi `high_contrast` bật, bỏ blur, dùng viền chức năng 2 device px, ưu tiên 7:1 cho chữ chính và vẫn giữ ngưỡng tối thiểu 4.5:1 cho chữ, 3:1 cho dấu hiệu chức năng.

### Sáu trạng thái

Mọi công thức dùng chung `ControlState { hovered, pressed, selected, keyboard_focus, disabled }`. `Rest` là giá trị mặc định theo component. Từ base đã chọn, áp một ΔL theo pointer rồi tint selected. Keyboard focus là lớp độc lập lên state logic, không di chuyển nội dung. Disabled giữ dấu logic nếu cần, dừng hit và bỏ hover/pressed/focus. Nếu một hành động vẫn đang xác thực hoặc đang tiến hành, thông báo tiến độ là tín hiệu hoạt động riêng.

| Semantic | Fill chung | Foreground, hình và dấu |
| --- | --- | --- |
| `interactive.rest` | Bề mặt component hoặc transparent trên parent | Tonal elevation và hairline `border.control` nếu có hộp. Input dùng `border.control_emphasis` khi cần ranh giới rõ. |
| `interactive.hover` | `metric.hover_dl` từ base tương ứng | Giữ nội dung cùng chỗ. Viền của control có hộp dùng `border.control_emphasis`. Solid blend `on_fill × alpha_08` lên fill. |
| `interactive.pressed` | `metric.pressed_dl` từ base tương ứng | Giữ hit rect và độ rõ viền từ Hover. Solid blend `on_fill × alpha_12` lên fill. |
| `interactive.selected` | Tint 8% trên base đối với tonal/ghost, giữ solid với variant filled | `accent.mark` hoặc `state.*.mark` kèm check, filled icon, thumb đổi vị trí hoặc vạch chọn. |
| `interactive.focused` | Giữ fill của state logic | Ring `line.focus` và gap `metric.focus_gap` trong slot đã dành. Nếu bị clip ở viewport, đưa ring vào trong và dùng halo khi cần. |
| `interactive.disabled` | `bg.inset` cho control có hộp, transparent cho ghost | `fg.disabled`. Label giải thích lý do dùng ink đọc được trên parent. |

### Preset Geometry Profiles

`purified` là tên hướng thiết kế của profile `island`. ID runtime và bốn preset hiện có được giữ nguyên. Các cột dưới là giá trị mặc định KDS theo profile, tính bằng logical px trừ viền. Density là lookup rời rạc theo tuple, cùng typography và cùng lưới token.

| Token hoặc hành vi | `island` (Purified) | `omarchy` | `swiss` | `ghost` |
| --- | --- | --- | --- | --- |
| `density` | regular | compact | tight | regular |
| `panel_inset / section_gap / item_gap` | 16 / 16 / 8 | 12 / 12 / 6 | 12 / 12 / 4 | 16 / 16 / 8 |
| `row_h / control_h / control_pad_x` | 40 / 36 / 12 | 36 / 32 / 10 | 32 / 32 / 8 | 40 / 36 / 12 |
| `panel_radius / card_radius / control_radius` | 24 / 12 / 8 | 0 / 0 / 0 | 0 / 0 / 0 | 20 / 12 / 8 |
| `bar_thickness / edge_inset / end_inset` | 36 / 0 / 0 cho rail phụ | 42 / 0 / 0 mặc định preset | 30 / 0 / 0 | 30 / 0 / 0 khi peek |
| `bar_edge / shape` | top center theo Island, cạnh bổ sung theo config | left rail, radius 0 | top text strip, radius 0 | cạnh cấu hình, radius 0 khi peek |
| `bar_border` đối với chrome | 1 device px ở mép tự do | 1 device px mép trong | 1 device px ở mép phân khu | 0 khi ẩn, 1 device px khi peek |
| `island_margin_top / flare` khi bật | 8 / 12; notch flush | 8 / 12; notch flush | 8 / 12; notch flush | 8 / 12; notch flush |
| `overlay_border / compositor_blur` | 1 device px / opt-in | 1 device px / off | 1 device px / off | 1 device px / off |
| Dock mặc định | giữ cấu hình | giữ cấu hình | giữ cấu hình | giữ dodge/peek nếu bật |

Bán kính chrome mặc định lấy giá trị nhỏ hơn giữa radius của component và trần theo vai trò panel/card/control. Tooltip, OSD, loupe, nút compact và pill thuộc các vai trò này. Ở Omarchy và Swiss, cả vỏ lẫn đường hover/focus theo contour vuông. Avatar, status dot, thumb, track, gauge và hình Island floating/notch khi bật có hình học riêng. Áp công thức đồng tâm sau khi resolve profile và override.

`ghost` ẩn toàn chrome theo hợp đồng reveal hiện có, mục tiêu tương tác giữ nguyên khi hiện. Bar Omarchy 42 có side inset 4 nếu cụm control cần hở, phần lẻ chia hai bên sau snap. Mặc định ring focus theo `line.focus`, bar 24 có ring inset để không lấn vào target kề. Phân vai start/center/end theo hướng đọc và cạnh. Dọc xoay logic luồng, nhãn vẫn theo contract hiện có. Thanh ngang sở hữu các góc. Bar instances, slots, monitor bindings, exclusive zones, peek và hành vi `kaze-share` giữ đường resolve hiện có. Mọi preset dùng cùng thứ tự elevation và bảng màu theo theme, dấu trạng thái, stroke focus, typography, icon family, contrast, lưới và motion. Gaps/border/rounding của cửa sổ Hyprland tiếp tục thuộc hợp đồng compositor. [Preset hiện tại](../../kaze-shell/crates/kaze-core/src/layout.rs) · [Hợp đồng bar và overlay](../../kaze-shell/AGENTS.md#bars-overlays-and-input)

## 3. Component tokens

### Giải mã bảng

Các dòng §3 tạo key kiểu `components.<id>`. Mỗi dòng kế thừa đầy đủ kích thước, bố cục, role và state từ bảng. Trong công thức, `P/S/G/R/H/X` lần lượt là `panel_inset / section_gap / item_gap / row_h / control_h / control_pad_x` của preset. `PR/CR/BR` là `panel_radius / card_radius / control_radius`. `fit` đo nội dung bằng type token, gồm padding và gap. `fill` dùng bề rộng slot sau min/max của cha. `fit ≥ n` hoặc `fill ≥ n` là giới hạn cùng trục. `auto` ở padding dọc nghĩa là `max(0, (height - measured_content_height)/2)` cho một hàng hoặc dùng inset chính của widget cho nhiều hàng. Kích thước ghi ở đây là giá trị tối thiểu tại `font_scale = 1.0`. Với font scale hiện có từ .75 đến 2.0, đo line box đã scale, mở rộng row/control hoặc reflow và cuộn theo hợp đồng của view. Bar giữ chiều dày và đo trước không gian text để cắt ở biên grapheme nếu cần. Hit rect giữ kích thước tối thiểu và tránh clip dấu focus. Mọi số trong bảng là trường default của token được nêu hoặc tham chiếu tới primitive qua công thức, kể cả bề rộng, trục hay kích thước nội dung riêng.

Trong bảng, `D / Rest / C / F / 0` ở cột viền là hairline `border.decorative`, hairline Rest `border.control`, hairline chức năng `border.control_emphasis`, ring focus và `line.none`. `L1–L3` tra bảng Elevation. Dùng giá trị logical cho layout. UI tương tác có hit rect ≥ 24 × 24, kể cả control vẽ nhỏ. Slot 24 giữ ring bên trong mép nếu gap ngoài xâm lấn target kề.

### Công thức trạng thái dùng chung

Mỗi component hoặc macro chỉ định một công thức. Hành động con dùng công thức riêng, vỏ tĩnh giữ nguyên. Cột Rest của bảng component quyết định fill, ink và viền gốc.

| Công thức | Rest | Hover | Pressed | Selected / On | Keyboard Focused | Disabled |
| --- | --- | --- | --- | --- | --- | --- |
| `action` | Base trong bảng | `interactive.hover` | `interactive.pressed` | `interactive.selected` và dấu chọn khi model hỗ trợ trạng thái | `interactive.focused` | `interactive.disabled` |
| `solid` | Fill role kèm on-fill | Overlay on-fill 8% | Overlay on-fill 12% | Giữ fill, thêm check/on-fill nếu là người chọn | Focus ring với halo theo contrast | `interactive.disabled` |
| `choice` | Base trong bảng và dấu off nếu có | Hover giữ nguyên dấu logic | Pressed giữ nguyên dấu logic | Tint + vạch/check/filled icon; switch dùng track accent và thumb phía on | `interactive.focused` | Inactive, dấu logic vẫn có hình |
| `editor` | Inset hoặc track theo bảng. Input dùng viền C, caret hiện khi edit đang kích hoạt. | Hover lên vỏ | Pressed lên vỏ, caret theo logic con trỏ | Selection/preedit theo văn bản, hoặc thumb theo giá trị | Ring + feedback caret/track nếu hỗ trợ | Inactive; lỗi hoặc trạng thái tiến hành có nhãn bên ngoài |
| `media` | Khung trong bảng, nguồn ảnh đúng màu | Hiệu ứng hover trên khung, ảnh giữ nguyên | Hiệu ứng pressed trên khung | Ring/check phía ngoài pixel nguồn | Focus ring ngoài khung hoặc inset | Khung inactive; nội dung còn đọc được nếu cần |
| `static` | Base trong bảng | Giữ Rest | Giữ Rest | State dữ liệu đã resolve trước khi vẽ; hình học cố định | Giữ Rest | Nếu nguồn vắng, dùng empty/message hoặc ẩn theo nơi gọi |
| `transient` | Vỏ tĩnh khi mở, con theo recipe | Vỏ giữ Rest | Vỏ giữ Rest | Token con biểu diễn item được chọn | Dấu focus do con sở hữu | Hàng unavailable theo recipe con; vỏ đóng theo hợp đồng hiện có |

### Primitives và component dùng chung

Cột hộp lần lượt là `height × min_width`, `pad_x/pad_y`, `icon_size/icon_text_gap`, `radius/viền`. Dấu `—` nghĩa là slot không tồn tại. Hộp icon-only chiếm một ô vuông theo height. Các mã `bg`, `fg`, `accent`, `state`, `data` và `text` là semantic token đã định nghĩa.

| Key | Hộp | Rest, typography và dấu hiệu | Công thức |
| --- | --- | --- | --- |
| `button.primary` | H × 64, X/auto, 16/G, BR/0 | `accent.fill/on_fill`, `label_md` | solid |
| `button.secondary` | H × 64, X/auto, 16/G, BR/Rest | `bg.card/fg.primary`, `label_md` | action |
| `button.ghost` | H × 40, X/auto, 16/G, BR/0 | Parent / `fg.primary`, `label_md` | action |
| `button.icon` | 32 × 32, auto/auto, 16 hoặc 18/—, BR/0 | Parent / `fg.secondary`, nhãn tooltip theo owner | action |
| `button.icon_compact` | 24 × 24, auto/auto, 12 hoặc 14/—, XS/0 | Parent / `fg.primary`, tooltip ở các nơi đã có | action |
| `button.pill` | 32 × 40, 10/auto, 16/6, pill/0 | `bg.card/fg.primary`, `label_sm`; selected có check 12 | choice |
| `button.danger` | H × 80, X/auto, 16/G, BR/Rest | `label_md`, `state.danger.ink` trên ghost. Chỉ pha armed của action 2 bước dùng `state.danger.fill/on_fill` và nhãn xác nhận rõ. | action / solid khi armed |
| `toggle` | 24 × 40 cho hit, track 20 × 36, 2/2 quanh thumb 16, —, pill/Rest | Off `bg.track/border.control` + thumb `fg.secondary`; On track `accent.fill` + thumb `accent.on_fill` di chuyển 16. Label ngoài hộp `label_md` gap G. Checkbox/menu dùng glyph ô vuông rỗng hoặc check 12 trong ô 16 theo state. | choice |
| `slider` | 24 × 96, 6/auto, 16/G nếu có label ngoài, pill/Rest track | Track 4 `bg.track` với viền dịu. Range fill dùng `accent.mark` hoặc role trạng thái, thumb 12 dùng `fg.primary` + halo nếu cần. Khi cần định vị hai đầu, thêm marker 1 device px dùng `fg.secondary`. `mono_tabular` cho số. Thumb center kẹp vào phần track khả dụng. | editor |
| `input.text` | H × 120, X/auto, 16/G nếu có, BR/C | `bg.inset`, `body_md/fg.primary`, placeholder `text.placeholder`. Error đổi border và có dòng `caption/state.danger.ink`. Password giữ masking, caret riêng; preedit theo contract input. | editor |
| `input.search` | 40 × 160, X/auto, 16/G, BR/C | Kế thừa input với icon search leading, hint `label_sm` khi rỗng, clear dùng icon compact ở nơi đã có. | editor |
| `badge.label` | 20 × 20, 6/auto, 12/4 nếu có, pill/D | `micro` hoặc `mono_tabular` cho count. `bg.card/fg.secondary` hay `state.*.tint/ink`, giữ min 24 nếu bấm được. | static / choice khi điều khiển |
| `badge.dot` | 4 × 4, 0/0, —, pill/0 | `accent.mark` hoặc `state.*.mark` với `label_sm`/icon lân cận, hit lấy từ owner. | static |
| `progress` | track 4 × 48, 0/0, —, pill/Rest | `bg.track`, `accent.mark` hoặc `state.*.mark`, value `mono_tabular` nếu có. `progress.expiry` dải 2 logical px khi toast có expiry. | static |
| `hairline` | 1 device px × fill, 0/0, —, none/0 | Màu `border.divider`, dùng `border.control_emphasis` khi chính nét là dấu chức năng, đảo trục với divider dọc. | static |
| `tooltip` | fit ≥ 24 × fit ≥ 24, 8/4, 12/4 nếu có, SM/D | `bg.top/fg.primary`, `caption`, cách owner 6, width cap 224, đảo phía khi sát mép. Hộp tĩnh, mở/đóng theo trigger hiện có bằng `spring_snappy`. | transient |
| `scrollbar` | viewport × 24 hit, track 4, 0/0, —, pill/Rest | `bg.track`, thumb `fg.secondary` dài tối thiểu 24, công thức theo visible/total. Áp ở nơi có affordance scroll hiện hữu hoặc cấu hình, các view chỉ slice dữ liệu dùng recipe latent. | editor |
| `list_row` | R × 96, X/auto, 18/G, BR/0 | Parent / `label_md/fg.primary`, metadata `caption/fg.muted`, value `mono_tabular`, check/vạch khi chọn. Dòng hai dùng `row.detail_h = max(R, 44)`. | choice |
| `card` / `tile.quick` | fit ≥ 40 × 80 / 56 × 88, G/G, 20/G, CR/D hoặc CR/Rest | `bg.card`, `title_md/fg.primary`, `caption/fg.muted`. Quick tile chọn có icon dấu và nhãn, nút phụ có target riêng. | static / choice |
| `context_menu` / `popover` | fit ≥ 40 × 144, 8/8, theo row, PR/L2 | Vỏ `bg.popover`; header `label_sm/fg.secondary`, nhóm cách G và hairline. Row `list_row`, biểu tượng menu 16, accelerator `caption`. Anchor offset 4 trừ offset config, clamp theo output. | transient |
| `nav.tab` / `nav.sidebar` | 32 × 40 / R × 44, X/auto, 16/G, BR/0 | `label_sm` hoặc `label_md`; dấu chọn 2 device px hoặc check 12, cùng `accent.mark`. Compact icon-only giữ target. | choice |
| `avatar` | 40 × 40, 0/0, 20/—, pill/D | Clip ảnh hoặc initials `title_md` trên `bg.card`; modal avatar lớn dùng 64 hoặc 72 theo owner. User selector có dấu chọn ngoài. | static / media |
| `thumbnail` | fit ≥ 32 × 48, 0/0, 20/—, CR/D | `bg.image_well` và ảnh giữ aspect. Fallback icon hoặc monogram `label_md/fg.secondary`. Selection ring ở chrome độc lập. | media |
| `swatch` | 24 × 24, 2/2, 12/4 nếu chọn, XS/D | Màu mẫu nguyên gốc, viền đối cực nếu cần, nhãn `mono_tabular` ở ngoài mẫu. | static / choice |
| `sparkline` / `graph` | 24 × 48 / 96 × 120, 4/4, —, SM/0 | `data.line/fill/axis/marker`, line 1.5 logical px, caption legend và số tabular. Thưa sau khi chiếu ra pixel, giữ cực trị, đánh dấu điểm có nghĩa hoặc zero, series theo role và marker. | static |
| `meter` / `gauge` | 20 × 40 / 48 × 48, 4/4, —, pill/0 | `mono_tabular` kèm vạch hoặc arc 1.5, `data.line` và track control. Giữ tabular khi giá trị thay đổi. | static |
| `visualizer` | 24 × 48, 4/4, —, SM/0 | `accent.mark` hoặc `fg.secondary`; Bars/Wave/Rings với khoảng tối thiểu 1 device px giữa cột, sóng dùng `line.graph`. Cập nhật theo PCM và dừng khi không còn demand. | static |
| `empty` / `error_message` / `section_header` | fit ≥ 24 × fit, 0/4, 16/G nếu có, none/0 | `body_md/fg.secondary`, lỗi `state.danger.ink`, heading `title_md/fg.primary`. Hộp thông tin có action theo button nếu đã có. | static |
| `app_icon` / `sni_icon` | icon 16–40 / 16–20 theo host, 0/0, —, CR/0 | Ảnh thương hiệu, fallback `IconKind` hoặc initials; saturation/fit theo §4. Hit thuộc row/button cha. | media |
| `key_hint` / `page_indicator` | fit ≥ 18 × 20, 6/2, —, XS/D | `caption` hoặc `mono_tabular` với `fg.muted`, dấu trang hiện tại dùng `accent.mark`. Gắn vào owner thay vì giành focus. | static |
| `edit.handle` / `edit.guide` | marker 8 × 8 trong target ≥ 24; guide 1 device px × fill, 0/0, —, XS/D | `capture.handle/guides`, dấu đối cực dùng `line.hairline`. Handle hover/pressed hiện qua viền; guide theo dữ liệu vị trí. | choice / static |

### Macro surfaces

Khi bảng ghi nhiều ID, mỗi ID là một variant của đối tượng chứa. Kích thước là mặc định bố cục với token riêng của surface. Vỏ L2/L3 dùng `transient`, vỏ L0/L1 và vỏ của media full-output dùng `static`. Hit thành phần con dùng công thức của primitive được gọi. Độ dày logic, anchor, giới hạn config cũ và trạng thái dữ liệu là input cho spec. Tất cả panel dùng gap nhóm S, gap item G và radius PR, trừ trường xác định riêng dưới đây. Modal chỉ dùng scrim khi hợp đồng hiện có có scrim. Mọi phần tử có hit mới giữ thứ tự và affordance của phần hiện có.

| Component | Hộp và phân tầng | Thành phần, chữ và trạng thái |
| --- | --- | --- |
| `surface.bar.{top,bottom,left,right}` | Cạnh từ profile/config, thickness profile, chiều dài fill hoặc config, inset 4 dọc cụm và G giữa cụm. L0 `bg.bar`, viền profile. | Section start/center/end, modes solid/segments và rail phụ giữ layout. Bộ công cụ widget dùng `button.icon_compact`, badge, value label, meter, visualizer và tooltip. Pill workspace đang chọn dùng nền accent, chữ tương phản và kích thước lớn hơn trên trục bar. Swiss dạng chữ có dấu chọn riêng. Workspace có cửa sổ dùng nền tonal; clock/date, % pin, tốc độ và audio `mono_tabular`; title/media/exec dùng label một dòng. Network, Bluetooth, volume, mic, battery, brightness, KB layout/lock, compositor/window, recording/share/privacy, tray, night light, caffeine, DND, CC, capture/picker/clipboard, launcher/switcher, power và plugin chọn icon/role theo trạng thái thật. Widget thụ động dùng static. |
| `surface.window_menu` | Context menu L2 từ widget cửa sổ, width theo `fit` ≥ 144, inset 8, row R. | Fullscreen, Float, Pin và Close theo backend, dùng row/action, danger cho Close và check 12 cho state còn active. |
| `surface.island.{collapsed,compact,expanded}.{floating,notch}` | Collapsed 168 × 32, compact 264 × 44, expanded max 448 × fit (đảo sang w × h); panel inset 12 và gap 6, header duy trì trục giữa. Vỏ L2, floating pill ở compact; expanded PR và body reflow. Notch flush, hai tai 12, bỏ stroke/specular trên đoạn chạm mép output. | Header clock/activity chips stable, compact OSD/notification/now playing/record/share dùng badge, label, progress và icon. Expanded order media rồi recording/display/hoạt động, artwork 40, chữ `title_md/body_md`; media bố trí 3 nút centered, track slider seekable hoặc progress static, giữ toạ độ nút qua spring. Record timer tabular; record/share dùng semantic mark + nhãn, notification giữ affordance mở hiện có. Anchor không đổi qua morph, hit dùng geometry đã resolve. |
| `surface.dock` | Thanh dọc/ngang L2, min 48 trên trục ngắn, inset 8, gap 8; app slot 48 với ảnh 40, dùng kích thước từ config khi được đặt. | Pinned/running/active, nhiều instance và fallback title; app button theo media và dấu running/dấu selected. Tooltip theo recipe, menu pin/unpin, New Window, Close và các desktop actions dùng context menu. Giữ reveal/dodge; magnification là transform có giới hạn trong config, không vẽ vượt backing. |
| `surface.osd.{volume,mic,brightness,keyboard_layout,lock_keys}` | 224 × 48, inset 12/8, icon 20, gap 8, radius 12, L2. | Icon và `label_md`, value `mono_tabular`, level qua progress. Mute icon variant và label; layout/caps/num dùng badge hoặc label. Standalone passive. Đường hấp thụ vào Island dùng cùng role theo compact, riêng keyboard layout standalone. |
| `surface.notification.{normal,critical,grouped}` | Width 340, h fit, inset 12, gap 8, app icon 24, radius PR, L2. Critical viền chức năng `state.danger.mark` ở leading, cùng bố cục; stack gap 8 ngoài card. | Header app, title `title_md`, body `body_md` tối đa 2 dòng collapsed, nút close icon compact. Default action trên row, action button cách G, count badge cho nhóm; progress expiry khi có. Low/normal giữ mức ưu tiên bằng chữ và cấu trúc hiện có. Critical bỏ expiry. Vỏ transient, controls action, group expander choice. |
| `surface.launcher.{list,grid,dmenu,calculator,unicode}` | Width 560 giới hạn output, h fit, inset P, L2. Search 40. Row R, grid tile min 96 × 80 có ảnh 32 và label `label_sm`. | Apps, panels, provider/plugin rows, category chips, view toggle, wallpaper tile/thumbnail, calculator formula `body_md` + kết quả `mono_tabular`, dmenu prompt, choice rows, empty/error, key hint/selection. Route `unicode` bao phủ nội dung Unicode và emoji do client đưa vào, qua rich layout và fallback. Stock providers giữ Apps, Calculator, Panels, Wallpaper theo hợp đồng hiện tại. |
| `surface.clipboard` | Width 560, h fit, P/G, L2, input.search, row R hoặc row detail, thumbnail 48 × 32. | Preview text/image/URI, empty và search zero results, pinned badge/check, age/MIME label, delete/clear/paste/copy/pin theo action hiện có và palette danger. Marker chọn rõ bên cạnh text. Giá trị collection `mono_tabular`. |
| `surface.switcher.{carousel,grid,compact,icons}` | L3, P/G; preview max 280 từ config tương thích, frame ratio từ source. Tab compact R, icon tile 48 × 48 với icon 32. | Carousel/Grid dùng thumbnail và title plate giữ tương phản. Compact/Icons dùng app icon/fallback, tên ellipsis, active/accent ring và title/filter bất kể thumbnail có sẵn. Search và metadata/hint giữ riêng theo mode. Page indicator dùng recipe latent như ở view chỉ slice. Click/selection/commit theo contract. |
| `surface.session` | Width 400, h fit, P/S, L3; button grid dùng tile ≥ 88 × 56, icon 20. | Lock, Suspend, Hibernate, Logout, Reboot, Reboot UEFI, PowerOff theo khả năng hiện có. Hai bước dùng cùng vị trí mục tiêu và đổi sang danger armed kèm nhãn. UI cancellation và reason giữ legibility trên nền riêng. |
| `surface.polkit` | Width 448, h fit, inset P, L3, icon 24; input 40, buttons 36. | Title `title_lg`, mô tả retry/identity `body_md`, error `state.danger`. Cancel secondary và Authenticate primary, pending progress/message. Password masked, thao tác IME và lựa chọn giữ contract xác thực. |
| `surface.tray_menu` | L2 context menu từ anchor item SNI, w fit ≥ 144, padding 8. | Icon SNI symbolic hoặc art, hàng DBusMenu dùng list_row, hairline cho group, check 12 thay cho ký hiệu text của trạng thái đang bật, disabled row không hit. |
| `surface.capture.region` | Fullscreen theo output, scrim capture bên ngoài selection, biên selection theo hairline dữ liệu, plate dim/coordinates min 24 h. | Preview frozen dùng ảnh nguyên, dimension và HEX `mono_tabular`, hint caption, bắt đầu/kéo/chốt theo con trỏ và biên selection hiện có. Biên có hai màu đối cực để đọc được trên nguồn tùy ý. |
| `surface.capture.annotation` | Toolbar L2, inset 8, gap 4, icon button 32 × 32, tool choice; canvas từ kích thước ảnh nguồn. | Select, Arrow, Rect, Ellipse, Line, Pen, Highlight, Text, Blur, Pixelate, Step, Crop; các action Pad/Fill/Undo/Redo/Copy/Save/Close. Text editor, crop/selection outline, status và số Step tabular. Swatch dữ liệu và stroke người dùng lấy từ tài liệu ảnh, dùng `line.annotation` làm giá trị khởi đầu khi chưa có input. |
| `surface.capture.loupe` | Plate tối thiểu 120 × 40, swatch 24, inset 8, gap 8, radius SM, L2. | Swatch màu thật + `mono_tabular` cho HEX/RGB/HSL/OKLCH, hint `caption` theo mode hiện hữu. Readback lấy frozen screenshot trước khi chrome được map. |
| `surface.canvas.{desktop,lockscreen,edit}` | Viewport fill. Widget card inset 12, gap 8, CR/D, dữ liệu position/size theo config. Edit HUD L2, inset 8, gap 4, icon button 32. | Clock `display_sm`, SystemMonitor graph/meter, MediaPlayer ảnh và controls, Weather icon/value, CalendarAgenda date/rows, TodoNote body, Image/Sticker payload, QuickLaunch app parts, HardwareStatus meter/badges. Plugin widget group qua cùng primitives. Edit có layer selector, Done/Cancel, Undo/Redo, add và các action hiện có, selection/lasso, grid, guides, 8 resize handles và rotate handle, feedback choice trên mỗi affordance. |
| `surface.settings` | Xdg viewport hiện có, P/S, L0 root, sidebar L1 và content card. Sidebar target R, width 176 nếu có chỗ, control H. | Appearance, Wallpaper, Bars, Island, Dock, Canvas, Notifications, Launcher, Display, Idle, Services, System. Sidebar nav, headline, group header/hairline, row/label/description, toggle, slider + value, input, swatches, button, option picker/selection, reset/undo và pending/error. Search, kết quả tìm kiếm và drilldown dùng input.search, row và nav. Focus và scroll phục hồi theo view, responsive reflow trước khi giảm target. |
| `surface.lock` | Mỗi output fill, nền ảnh/scrim, clock `display_xl`; auth card max 384, P/S, L3, avatar 72. Khi thiếu ảnh, mặc định `lockscreen.background_color = "auto"` dùng `bg.base`. Giá trị hex giữ màu nền do người dùng chọn. | Ngày `title_md`, name `title_md`, prompt và password input 40, error/pending/prompt hint, fingerprint state, Caps Lock badge khi có; các auth states dùng chung mapper với greeter, shake theo contract. Lock widget nằm trên cùng wallpaper stack trước auth content. |
| `surface.greeter` | Fill theo output, chung clock/backing và auth card lock, avatar 72. Selector/action R. | User/session bằng row choice, tên + metadata, password hoặc prompt và trạng thái greetd, fallback initials. Power actions theo khả năng, button recipes của session nếu đủ điều kiện. Auth card repaint từ config public snapshot. |
| `surface.wallpaper` / `screen_corners` / edge trigger | Artwork full, overview backdrop giữ các biến đổi nguồn; bezels `bg.base` mặc định hoặc config màu user, 12 radius, dùng concave clip. Edge trigger giữ geometry hit hiện tại. | Wallpaper transition từ event, `spring_gentle` chỉ với chrome hiện diện và không thay easing override hiện tại của media. Corners passive. Input-only triggers và hot corners dùng clear, tạo không pixel. |

### Control Center

`surface.cc` giữ chiều cao mục tiêu 560, vỏ L2, inset/gap P/S/G và title `title_lg`. Width mặc định phụ thuộc mode sidebar. Tính phần nội dung sau khi trừ sidebar và hai lần inset P.

| Sidebar | Width panel | Width sidebar | Width nội dung ở P=16 |
| --- | ---: | ---: | ---: |
| `full` | 600 | 144 | 424 |
| `compact` | 504 | 48 | 424 |
| `none` | 456 | 0 | 424 |

Dùng `min(requested_width, available_output_width)`, với chiều rộng khả dụng tính theo output logical đích sau khi trừ lề 12 mỗi bên. Giữ `control_center.width` người dùng đặt rõ làm requested width. Giá trị 480 từ mặc định phát hành cũ được xử lý qua migration mặc định ở §5. Clamp chiều cao theo output cùng cách. Khi thiếu chỗ, reflow lưới và hàng theo width nội dung, ưu tiên giữ Calendar/Sysmon/Network đọc được và hit tối thiểu 24. Cùng một layout đã resolve cho native tabs, plugin panel, hit-test và slider drag. Header/section giữ baseline, trường auth dùng viền C, menu phụ cấp L2. Danh sách dùng recipe scrollbar latent.

| Variant | Thành phần và state |
| --- | --- |
| `cc.home` | Avatar/hostname/uptime, quick tiles Wi-Fi/Bluetooth/DND/Night Light/Caffeine/Theme, slider brightness/volume, media art/track/transport, Layout/Display/Record/Settings, Lock/Suspend/Reboot/Shutdown theo capability và plugin cards. Tile choice, action hoặc static theo model. |
| `cc.network` | Wi-Fi và VPN toggles, active connection tile, SSID rows/security icons/signal, input mật khẩu khi kết nối, link info, scan/connect/disconnect action, failure/empty. |
| `cc.bluetooth` | Power/discovery toggle, rows paired/available, connect/disconnect/remove, label trusted/connected, pin hoặc error message khi model phát sinh, empty. |
| `cc.audio` | Sink/source rows, mute/levels/slider và value, route selector và streams/peak hoặc spectrum nếu có dữ liệu. Role muted đi kèm icon biến thể. |
| `cc.sysmon` | CPU/RAM/Swap/Net dùng gauge, nhiệt độ/OS/kernel/CPU model/uptime theo availability, giá trị số `mono_tabular` và data legend. Sparkline là recipe latent khi model có lịch sử. |
| `cc.weather` | Icon trời, nhiệt độ `display_sm`, thông tin địa điểm, caption cập nhật, hàng current/forecast theo nguồn có, refresh action, missing/error message. |
| `cc.screentime` | Tổng `display_sm`, top app rows, bar so sánh, date/time tabular, reset action và empty. |
| `cc.calendar` | Header tháng, prev/next compact, weekdays `caption`, day cell ≥ 24 × 24 choice nếu có hit, dấu today và event marker, agenda row, sync action. |
| `cc.notifications` | Lịch sử nhóm/empty, DND toggle và clear action, notification list row, app icon, timestamp, badge/critical mark. |
| `cc.plugin` | Registry content dùng card, label, toggle, progress, row và icon mapping; native shell resolve token, plugin descriptors cung cấp nội dung và trạng thái mà model hỗ trợ. |

## 4. Iconography, typography và raster

### Biểu tượng

Chọn **Material Symbols Rounded vector nhúng** cho chrome. Tận dụng `IconKind` và các path 24-unit đã có, giữ giấy phép và revision. Outline là mặc định. Filled variant thể hiện selected, đang chạy hoặc trạng thái đặc biệt khi nó bổ sung dấu khác như text, thumb hoặc marker. Dùng `fg.primary/secondary` cho hành động phổ thông, `accent.mark` cho active và `state.*.mark` khi mang trạng thái. Các glyph UI cũ và vector đơn lẻ mang nghĩa control cùng đi vào registry này. Chuỗi do người dùng cấu hình hay app cung cấp đi qua xử lý text. [Material Symbols axes](https://developers.google.com/fonts/docs/material_symbols) · [Path registry và giấy phép hiện có](../../kaze-shell/crates/kaze-ui/src/material_paths.rs)

| Token size | Hộp mực mục tiêu trên slot | Vai trò |
| --- | ---: | --- |
| 12 | 10 | Check/menu mark, status cạnh text, badge |
| 14 | 12 | Action compact 24, edge status |
| 16 | 14 | Control label, workspace/OSD compact |
| 18 | 16 | Navigation và list row |
| 20 | 18 | Quick tile, OSD, transport |
| 24 | 20 | Modal/gauge/header icon lớn |

Chuẩn stroke-equivalent `1.5` logical px ở bản tham chiếu 24, `1.25` logical px ở variant 12–16. Đây là mục tiêu bề dày contour, vì paths hiện có là hình fill. Chuẩn hóa theo bounding box và optical mask, cho phép nudge tối đa ±.5 logical px theo từng trục. Dấu quan trọng giữ core khoảng 1 device px ở thang thấp. Ưu tiên bảng variant quang học hữu hạn thay vì làm dày mọi path bằng stroke. Căn nhóm vào ô vật lý. Đoạn thẳng nét một pixel có tâm trên lưới .5, đường cong giữ AA. Kiểm thử cả stroke, fill, disabled, đảo mode và space giữa glyph với label. Biểu tượng trạng thái mức pin/âm thanh và error/warning có variant xác định từ dữ liệu, tránh thay kích thước khi giá trị đổi.

Dock, Launcher và Switcher dùng app icon đã decode theo output size, fit aspect và clip đồng tâm, ưu tiên đúng kích thước nguồn hoặc SVG. Không phóng raster lên như một ảnh trung gian đã mờ. Dùng saturation mặc định của semantic hoặc override hiện có, giữ hue, transparency và thông tin thương hiệu, chỉ colorize khi asset symbolic hoặc đã bật override. SNI full-color giữ nguyên, fallback thiếu asset là Material placeholder hoặc initials theo nơi gọi. Ngăn nearest-neighbor cho ảnh app bình thường, chỉ dùng nó để phóng PNG nghiệm thu. Bắt raster vào vị trí pixel sau transform; overscan Dock giữ ở vùng đã dự trù. Pixel preview, wallpaper, annotation và swatch giữ dữ liệu nguồn.

Registry sau chuyển đổi có 94 symbol, 42 biến thể fill và 136 chuỗi path, tổng cộng 57 633 byte dữ liệu chuỗi. Renderer phân tích path vào `tiny-skia::Path` khi cần và dùng chung hình học đã chuẩn hóa giữa các mode và scale. Gallery có mẫu ở sáu cỡ 12/14/16/18/20/24. Đo PSS bằng sampler tại cold idle, lúc mở giao diện và sau khi đóng giao diện để quan sát bộ nhớ giữ lại. [Lazy vector renderer](../../kaze-shell/crates/kaze-ui/src/icons.rs) · [Gallery](../../kaze-shell/crates/kaze-ui/examples/kds_gallery.rs)

### CPU 2D và fractional scale

Pipeline shell dùng `smithay-client-toolkit` và `wl_shm` cho Wayland, `tiny-skia` cho 2D CPU, `ab_glyph` cho fast path và `cosmic-text` cho shaping. Ngân sách renderer của tiến trình shell là 0 VRAM, 0 GTK/Qt/EGL/wgpu. Compositor sở hữu khâu tổng hợp output.

1. Giữ `SurfaceSpec`, layout, hit map và tọa độ IME logical. Khi compositor có fractional scale và viewport, tính `buffer_extent = round_half_away(logical_extent × preferred_units / 120)` cho từng trục với checked arithmetic. Giữ `wl_surface.set_buffer_scale(1)`, viewport destination bằng logical extent. Khi thiếu protocol, dùng integer buffer scale. Lấy nguồn transform raster chính xác từ kích thước buffer đã làm tròn, áp cùng transform cho clip, border, dịch animation, ảnh và caret, rồi damage theo buffer pixel. Triển khai theo đường Lock đã có và dùng chung cho layer và xdg, gồm Settings/Greeter. [Wayland fractional-scale protocol XML](https://github.com/wayland-mirror/wayland-protocols/blob/main/staging/fractional-scale/fractional-scale-v1.xml) · [Lock buffer layout](../../kaze-shell/crates/kaze-lock/src/lib.rs#L165)
2. Với biên vẽ vào trong rect, snap cạnh ở device pixel `n = round(device_edge)`, đặt tâm stroke ở `n + .5` phía trong trái/trên hoặc `n - .5` cho phải/dưới. Divider đơn trục dùng tâm `floor(device_axis) + .5`. Nét focus 2 device px đặt tâm trên lưới số nguyên. Vẽ các mép trên path chung, bảo toàn vị trí tiếp tuyến vào góc cong. Không cộng .5 lần thứ hai trong logical transform hoặc vào baseline chữ. Các cạnh ngang/dọc ở 100% phải có đúng một pixel coverage cho hairline tại 1.0, 1.25, 1.5 và 2.0. Không ép mọi điểm cong lên lưới. Render headless và PNG compositor kiểm riêng vì output compositor có thể resample qua viewport.
3. Vẽ trực tiếp vào SHM slot bằng tiny-skia, tái dùng scratch/mask của renderer khi cần, premultiply một lần rồi convert sang channel order Wayland tại điểm commit. Fill top specular bằng path clip cùng silhouette và chỉ chiếm một device row ở cạnh thẳng. Bỏ blur pass của chrome. Giữ các xử lý backdrop thumbnail, decode và blur ảnh xác thực vốn chạy theo hợp đồng hiện hữu trên worker và các thao tác blur/pixelate của Capture.
4. Giữ fast ASCII một dòng và chỉ khởi tạo cosmic-text khi cần shape. Mở rộng `TypeRole`/rich style để đo và vẽ cùng `line_height`, weight 600 nếu face khả dụng, weight mạnh gần nhất theo face fallback cố định nếu thiếu, tracking quy đổi em cho cosmic-text. Dùng OpenType `tnum` cho text đã shape khi font có feature. Nếu thiếu, dùng fallback số mono hoặc digit cell cố định cho run số phù hợp, giữ cụm BiDi và glyph combining. IME candidate anchor, ellipsis, selection và caret dùng cùng layout glyph thực. Với Lock/Greeter/Polkit, policy credential hiện hữu quyết định masking, selection và khả năng IME trước khi chuyển vào primitive. Font, glyph, icon ảnh và text caches giữ giới hạn và vòng đời xả hiện có. Call site giữ đường `kaze_core::i18n::{I18nKey, t}`. Primitive nhận chuỗi Unicode đã resolve từ catalog hoặc ứng dụng. Fast path dựa trên nội dung ASCII, đường shape hỗ trợ Unicode, grapheme, BiDi và IME theo policy của caller. Catalog đóng gói hiện tại là `en.tsv`. Lựa chọn catalog và locale thuộc call site, còn primitive giữ khả năng render đa ngôn ngữ. [i18n API](../../kaze-shell/crates/kaze-core/src/i18n.rs) · [Catalog generator](../../kaze-shell/crates/kaze-core/build.rs#L31)
5. Giữ các render event do dirty/spec/frame callback, font lớn mở lười, wallpaper dựng palette ngoài mỗi lần paint. Release slot và render scratch khi đóng. Wave gate KDS đòi 0 polling, không thêm tiến trình, không timer paint khi đã settle và mục tiêu daemon hiển thị `0.00%` idle CPU trong cold sample. Sampler độc lập kiểm cứng shell 65 MiB, 80 MiB với wallpaper, shell+session ≤95 MiB, CPU tổng ≤0.20%, context switches ≤5/s, daemon ≤7 threads, zero early portals cả process/journal. Lấy số liệu cold 1920×1080 trước tương tác. [Renderer contract](../../kaze-shell/AGENTS.md#rendering-and-lifetime) · [T0 sampler](../../tests/vm/idle_sampler.py#L185)

## 5. Kiểu dữ liệu và override TOML

- `DesignTokens { colors, space, typography, radius, elevation, motion, icons, semantic, geometry, components }` là snapshot immutable. Dùng enums `TypeRole`, `ColorRole`, `ElevationLevel`, `IconSize`, `ControlPhase`, `ComponentId`, `LayoutPreset`; các field số có newtype `LogicalPx`, `DevicePx`, `Alpha` và thời gian. `ColorTokens` giữ đầu mối raw seed, hai bảng resolved, ramp và metadata contrast. Carry seed RGB tuỳ chọn từ worker trích palette wallpaper, dùng primary của theme tĩnh theo mode làm seed nếu nguồn tĩnh thiếu seed. Legacy `PaletteColors` tiếp tục cho theme export.
- `ComponentTokens` có các struct field typed cho geometry, recipe, typography, palette role, focus, icon và motion. `ControlState` chứa các cờ ở §2, với pressed có ưu tiên hơn hovered. Builder trả `ControlLayout` gồm visual/content/hit/focus/clip; raster dùng cùng spec và transform. Component không cấp quyền tương tác, focus hay state riêng ngoài logic đang có. Trường bất biến như contrast thresholds, 1 device px hairline và 24 target floor thuộc primitive schema.
- Đọc cùng transaction với `config.toml` và Settings Layer 2. Resolve mặc định KDS → profile → explicit legacy geometry → explicit `[design]`, so thứ tự layer trước giữa hai dạng override và ưu tiên key mới khi cùng layer. Giữ mặc định chuẩn trong profile, phân biệt shipped default và explicit override tại bước hợp nhất. Dùng bounds hiện có cho giá trị config cũ. Với CC, chuyển mặc định stock thành width theo sidebar khi triển khai, giữ giá trị file người dùng và mọi width explicit, kể cả 480. Dùng marker/provenance khi biết bản cấu hình được sinh từ stock. File cũ thiếu provenance được coi là explicit khi có key width. Dữ liệu được validate, chế độ blur có thể render opaque nếu composited contrast không đạt. Giá trị file giữ nguyên qua reload, reapply và rollback. Khi override mới sai kiểu, ngoài range, target nhỏ hơn 24 hoặc thất bại gate, reject transaction và giữ snapshot trước.
- Schema override mở theo key có kiểu, với các lá thẩm mỹ được hỗ trợ dưới đây. Những số còn lại nằm trong defaults Rust. `max_chroma` có miền .045–.100 và giới hạn cả accent ink lẫn fill, kể cả khi dùng hue mặc định. Gamut và contrast có thể kẹp thêm. `blur_opacity` thuộc [.92, 1]. Button min width token mới thuộc [40, 240] logical px. `selection_tint` dùng bảng alpha cấp 1, giới hạn `.04/.06/.08`, resolve lại contrast. Khi một override đổi, resolve layout, contrast và state của từng variant bị ảnh hưởng cùng lúc. Bản lock worker nhận subset snapshot cho presentation, greeter đọc public bundle phiên bản hóa với defaults khi đọc bundle cũ. [Settings transaction](../../kaze-shell/crates/kaze-core/src/config/settings.rs) · [Rust migration plan](UI_AUDIT_AND_MIGRATION.md#kiến-trúc-rust-đích)

```toml
[design.accent]
max_chroma = 0.085

[design.interactive]
selection_tint = "alpha_08"

[design.elevation]
blur_opacity = 0.94

[design.components.button.primary]
min_width = 72
```
