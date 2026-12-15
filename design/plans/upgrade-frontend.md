# Plan nâng cấp gói frontend (tụt major)

Trạng thái: **đã duyệt, dùng mặc định cho Q1–Q8** (2026-12-14). Đợt 0 (PR #3), Đợt 1 (PR #5), Đợt 2 (PR #7), Đợt 3 (PR #8), Đợt 4 (PR #9), Đợt 7 (PR #11), Đợt 8 (PR #12) đã merge (Đợt 7 làm trước Đợt 5–6 vì không đụng `sections/route`). Đợt 5 + 6 làm chung một PR trên nhánh `chore/fe-upgrade-5-mui`. Lập ngày 2026-12-14 trên nhánh `chore/upgrade-frontend`.

Nhánh này đã làm sẵn bước nhỏ: Dockerfile chạy `node:26-alpine` (Node 26 là Active LTS từ 10/2026) và `engines.node` là `>=24`.

## Nguyên tắc chung

- Mỗi đợt là **một nhánh / một PR** cắt từ `main`, theo thứ tự dưới đây. Đợt sau làm khi đợt trước đã merge.
- Mỗi đợt phải qua `pnpm lint`, `pnpm exec tsc --noEmit`, `pnpm test`, `pnpm build`. Sau đó bấm thử tay các màn ghi ở cột "Màn ảnh hưởng" (`pnpm dev`, bật `NEXT_PUBLIC_AUTH_SKIP=true`).
- Trước khi sửa mã ở mỗi đợt, **đọc migration guide chính thức** của từng major bị nhảy qua. Phần breaking change dưới đây là bản tóm tắt để ước lượng; các mục ghi *(cần xác minh)* chưa đối chiếu tài liệu.
- Tránh đụng `src/sections/route`, `src/api/alerting.ts`, `src/types/alerting.ts` khi nhánh L1 "Shadow" chưa merge. Các đợt MUI (4, 5) có sửa `route-list-view.tsx`, nên **xếp sau khi Shadow merge**.

## Hiện trạng dùng gói (khảo sát `src/`)

| Gói | Hiện tại → mới nhất | Dùng ở đâu | Màn thật dùng |
|---|---|---|---|
| `@mui/material` | 6.3 → 9.6 | 182 file | mọi màn |
| `@mui/lab` | 6.0-beta → 9.0-beta | chỉ `LoadingButton` (4 view) + theme override `loading-button.tsx` | login, alerts/[id], integrations, routes |
| `@mui/material-nextjs` | 7.3 → 9.6 | `app/layout.tsx` (`AppRouterCacheProvider` từ `/v16-appRouter`) | toàn app |
| `@mui/x-data-grid` | 7.23 → 9.19 | `DataGrid`, `GridColDef`, `GridPaginationModel`; locale `enUS`/`viVN`; theme override | alerts, integrations, routes, snapshots |
| `@mui/x-date-pickers` | 6.20 → 9.19 | `components/date-time-picker`, `hook-form/rhf-date-picker`, `custom-date-range-picker`, `locales/localization-provider` (`AdapterDateFns`) | Không màn nào dùng picker. `LocalizationProvider` bọc toàn app |
| `date-fns` | 2.30 → 4.4 | `utils/format-time.ts`, `custom-date-range-picker/utils.ts`, `locales/config-lang.ts` | mọi màn hiển thị thời gian (alerts, snapshots…) |
| `zod` + `@hookform/resolvers` | 3.24 → 4.6; 3.9 → 7.0 | chỉ `sections/auth/login-view.tsx` | login |
| `i18next`, `react-i18next` | 24 → 27; 15 → 18 | `locales/i18n.ts`, `locales/use-locales.ts` | toàn app |
| `framer-motion` | 11 → 15 | 13 file: `components/animate/*`, splash, scroll-progress, popover ở layout, 3 màn lỗi | layout, error/403/404/500 |
| `apexcharts` + `react-apexcharts` | 4 → 8; 1.7 → 2.2 | `components/chart/*` | **không màn nào** |
| `react-dropzone` | 14 → 20 | `components/upload/*` (qua `RHFUpload`) | **không màn nào** |
| `react-markdown` (+ rehype/remark) | 9 → 10 | `components/markdown/*` | **không màn nào** |
| `@iconify/react` | 5 → 6 | `components/iconify` | mọi màn |
| `mui-one-time-password-input` | 3 → 7 | `hook-form/rhf-code.tsx` (`RHFCode`) | **không màn nào** |
| `@microsoft/signalr` | 10 → 11 | **không import ở đâu** | — |

Hai điểm cần xử lý bất kể có nâng gói hay không:
- `tsconfig.json` có `baseUrl: "."` nhưng không có `paths`, và mọi import `src/...` đang dựa vào `baseUrl`. TS 6 đánh dấu deprecated, TS 7 bỏ hẳn.
- Có deep import nội bộ MUI: `@mui/material/styles/createTypography` (`components/text-max-line/types.ts`, `use-typography.ts`) và `@mui/material/styles/createPalette` (`theme/palette.ts`). Từ MUI v7, `exports` chặn import sâu hơn một cấp.

## Các đợt

### Đợt 0: Dọn dẹp, không đổi hành vi (nhỏ)
- Gỡ `@microsoft/signalr`: không có import nào, và backend Rust không có SignalR.
- Thêm `"paths": { "src/*": ["./src/*"] }` vào `tsconfig.json`, giữ `baseUrl` đến đợt TS.
- Đổi 3 deep import MUI sang API công khai, ví dụ `TypographyVariantsOptions` và `PaletteOptions` từ `@mui/material/styles`.
- Gỡ (hoặc giữ, xem câu hỏi Q2) các component khung không màn nào dùng: `chart`, `upload`, `markdown`, `RHFCode`, cùng các gói đi kèm. Nếu gỡ thì Đợt 6 gần như không còn việc.
- Màn ảnh hưởng: không có (chỉ đổi kiểu, đổi import).

### Đợt 1: Toolchain test (`vite` 5→8, `vitest` 1→5, `@vitejs/plugin-react` 4→6, `jsdom` 24→31)
- Nâng cả bộ cùng lúc vì vitest gắn với major vite tương ứng.
- Breaking chính:
  - Vite 6/7 đổi mặc định `resolve.conditions`, bỏ Node cũ (cần ≥ 20.19).
  - Vite 8 chuyển bundler sang Rolldown *(cần xác minh mức ảnh hưởng tới config chỉ dùng cho test)*.
  - Vitest 2–5 đổi `workspace` → `projects`, đổi pool mặc định, bỏ một số option cũ. Config hiện tại đơn giản (`globals`, `jsdom`, alias `src`) nên rủi ro thấp.
  - jsdom mới cần Node mới. Polyfill `matchMedia` trong `vitest.setup.ts` có thể không cần nữa.
- Màn ảnh hưởng: không có, chỉ ảnh hưởng `pnpm test` (2 file test).

### Đợt 2: Lint (`eslint` 9→10, `@eslint/js` 10, `globals` 17, `eslint-plugin-react-hooks` 5→7, `eslint-plugin-perfectionist` 4→5, `eslint-import-resolver-typescript` 3→4)
- Breaking chính:
  - ESLint 10 bỏ hẳn eslintrc (repo đã dùng flat config) và bỏ Node cũ.
  - `react-hooks` 6/7 đưa rule React Compiler vào preset. Config hiện bật rule thủ công nên ít đổi, nhưng có thể xuất hiện cảnh báo mới.
  - perfectionist 5 đổi tên một số option sort *(cần xác minh với các custom group hiện có)*.
- Rủi ro: `eslint-plugin-import` và `eslint-plugin-react` có thể chưa khai peer ESLint 10. Nếu vậy thì giữ ESLint 9 cho đợt này (xem Q4).
- **Kết quả (2026-12-15):** `eslint-plugin-import` 2.32, `eslint-plugin-react` 7.37, `eslint-plugin-jsx-a11y` 6.10 chỉ khai peer tới ESLint 9 → giữ `eslint`/`@eslint/js` 9.39 (Q4). Đã nâng các plugin tương thích; perfectionist 5 đổi `customGroups` sang mảng, `newlinesBetween` sang số, bỏ nhóm `object`. Quay lại ESLint 10 khi ba plugin trên hỗ trợ.
- Màn ảnh hưởng: không có. Có thể phải `lint:fix` lại thứ tự import trên nhiều file, nên **làm khi không có nhánh tính năng lớn đang mở** để tránh conflict.

### Đợt 3: Form (`zod` 3→4, `@hookform/resolvers` 3→7)
- Breaking chính:
  - Zod 4 đổi API thông báo lỗi (`message` → `error`, `errorMap` → `error`), dời `z.string().email()` sang `z.email()` (bản cũ vẫn chạy nhưng deprecated), đổi định dạng `ZodError`.
  - Resolvers bản mới tự nhận Zod 4. Cần kiểm yêu cầu peer `react-hook-form` *(cần xác minh)*.
- Màn ảnh hưởng: **login** (schema duy nhất). Test tay: bỏ trống, sai định dạng, đăng nhập đúng.

### Đợt 4: i18n (`i18next` 24→27, `react-i18next` 15→18)
- Breaking chính:
  - i18next 25+ đổi tên option (`initImmediate` → `initAsync`) và siết kiểu TypeScript của `t()`.
  - react-i18next mới siết peer React/i18next *(cần xác minh changelog 26/27 và 16–18)*.
  - Chỉ 2 file dùng trực tiếp.
- Màn ảnh hưởng: toàn app (chữ hiển thị, đổi ngôn ngữ ở `language-popover`, locale DataGrid / picker).
- **Kết quả (2026-12-15):** không cần sửa mã. App không gọi `t()`, `Trans` hay SSR helper; `fallbackLng: 'en'` đã khai rõ, file ngôn ngữ không có chuỗi rỗng (v27 đổi mặc định `returnEmptyString`). **Lỗi có sẵn (không do nâng cấp):** nút đổi ngôn ngữ không có tác dụng — trên cả i18next 24 (main) lẫn 27, chọn English không ghi `i18nextLng` vào localStorage và DataGrid vẫn tiếng Việt. Nghi `init()` không chạy phía client vì `app/layout.tsx` (server component) chỉ import side-effect `src/locales/i18n` (`'use client'`) — chưa xác minh, tách việc riêng.

### Đợt 5: MUI core (`@mui/material` 6→9, `@mui/lab`, `@mui/material-nextjs` 7→9)
- Làm từng major, mỗi major là một commit đã build xanh, dùng codemod `npx @mui/codemod`. *(Đính chính 2026-12-15: MUI không có v8, đánh số nhảy 7 → 9 để khớp MUI X, nên chỉ có 2 bước 6→7→9.)*
- Breaking chính đã biết (v7):
  - Package `exports` chặn deep import (Đợt 0 đã xử lý).
  - `Grid2` đổi tên thành `Grid`; `Grid` cũ thành `GridLegacy`. 3 file đang import `@mui/material/Grid2`: alert-details, overview, route-list.
  - Các prop `*Props` chuyển sang `slotProps`: `InputProps` 7 chỗ / 5 file, `inputProps` 1, `PaperProps` 2. Các prop này deprecated rồi bị bỏ ở major sau.
  - `LoadingButton` của lab được thay bằng prop `loading` của `Button`: sửa 4 view và theme override `loading-button.tsx`. Sau đó có thể gỡ hẳn `@mui/lab`.
- v8, v9: *(cần đọc migration guide; chưa đối chiếu)*. Kiểm thêm: theme `components` override (khoảng 42 file trong `theme/overrides`), `createTheme` gọi 2 lần ở `theme/index.tsx`, và `AppRouterCacheProvider` (đường import `v16-appRouter` có thể đổi).
- Màn ảnh hưởng: **mọi màn**. Ưu tiên test tay login, overview (Grid), alerts, alerts/[id], integrations, routes (form, `InputProps`, LoadingButton), nav dọc (`PaperProps`).
- Phụ thuộc: **sau khi nhánh Shadow merge**, vì có sửa `sections/route`.
- **Kết quả (2026-12-15):** `@mui/material` và `@mui/material-nextjs` 6/7 → 9.6.0, gỡ `@mui/lab`. Commit 6→7: `Grid2` → `Grid`, `LoadingButton` → `Button loading` (5 view), bỏ override `loading-button`, bọc `Number()` cho `theme.shape.borderRadius` (v7 có kiểu `number | string`). Commit 7→9: chạy codemod `deprecations/all` và `v9.0.0/system-props`, rồi sửa tay chỗ codemod sinh sai hoặc bỏ sót. Cụ thể:
  - Gộp `sx` thành mảng nhưng dùng sai biến `other.sx`.
  - `Iconify` phải khai riêng `width`.
  - `slotProps` của login, `rhf-select`, `rhf-autocomplete`, `default-props`.
  - `TablePagination` `back/nextIconButtonProps` → `slotProps.actions`.
  - Override `paragraph` của Typography bị bỏ.

  Lỗi chạy chỉ thấy trên trình duyệt: v9 bắt `MenuItem` phải nằm trong `Menu`/`MenuList`, nên bọc `MenuList` trong `language-popover` và `account-popover`. `AppRouterCacheProvider` (`v16-appRouter`) giữ nguyên.

### Đợt 6: MUI X + date-fns (`@mui/x-data-grid` 7→9, `@mui/x-date-pickers` 6→9, `date-fns` 2→4)
- Gộp chung vì `AdapterDateFns` phải khớp major date-fns, và X v8+ yêu cầu peer `@mui/material` ≥ 7, nên phải làm sau Đợt 5.
- Breaking chính:
  - Pickers v7 bỏ `components`/`componentsProps` (chuyển sang `slots`/`slotProps`). v7 dùng `AdapterDateFnsV3` cho date-fns 3+, v8 đổi lại thành `AdapterDateFns` (date-fns 3/4). v8 bật cấu trúc DOM mới cho field (`enableAccessibleFieldDOMStructure`), ảnh hưởng `slotProps.textField` và theme override `date-picker`.
  - DataGrid v8: `rowSelectionModel` đổi sang dạng `{ type, ids }`, đổi một số API toolbar/slot và đường import locale *(cần xác minh v9)*.
  - date-fns 3: chỉ còn named export, `date-fns/locale` vẫn dùng được, kiểu chặt hơn. v4 thêm hỗ trợ time zone, hầu như không phá API v3.
- Màn ảnh hưởng: alerts, integrations, routes, snapshots (bảng: phân trang, sort, locale vi), mọi chỗ định dạng thời gian (`format-time.ts`: tương đối, tuyệt đối, locale `vi`). Picker không có màn nào dùng, chỉ cần build qua.
- **Kết quả (2026-12-15):** gộp vào cùng PR với Đợt 5. Lý do: `@mui/x-data-grid` 7 khai peer `@mui/material` tối đa ^7, và khi chạy thật với material 9 thì rò prop `backIconButtonProps` ra DOM. Nâng `@mui/x-data-grid` và `@mui/x-date-pickers` lên 9.19.0, `date-fns` lên 4.4.0. Code không phải sửa: `AdapterDateFns`, locale, `format-time` và props của DataGrid đều qua `tsc`.
  - Sửa theme: `dayOfWeekFormatter` của picker nay nhận `Date` chứ không còn nhận chuỗi, nên bỏ override để dùng mặc định có bản địa hoá. Bỏ slot `baseFormControl` vì DataGrid v8 đã xoá slot này.
  - Locale `viVN` của DataGrid 9 chưa dịch `paginationDisplayedRows` (upstream để comment). Đã bổ sung trong `config-lang.ts` để vẫn hiện "x–y trong n".

### Đợt 7: Gói lẻ còn lại
- `framer-motion` 11→15: gói được đổi tên thành `motion` (`import { m, LazyMotion } from 'motion/react'`), API `m`/`LazyMotion`/`domMax` giữ nguyên. Ảnh hưởng: layout (popover, splash, scroll progress), các màn error/403/404/500.
- `@iconify/react` 5→6 *(cần xác minh breaking, wrapper chỉ có 1 file)*. Ảnh hưởng: icon mọi màn.
- **Kết quả (2026-12-15):** `framer-motion` 11.18 → `motion` 15.0 (Q8), 13 file đổi import sang `motion/react`. Motion siết kiểu `ease` (cubic-bezier phải là tuple 4 số) → `EaseType` dùng `Easing` của motion. Motion 13 bỏ lọc prop bằng `@emotion/is-prop-valid`: thử `m.button` làm `component` của MUI (header, settings), trang lỗi — không có cảnh báo prop. `@iconify/react` 5.2 → 6.0: không phải sửa mã.
- Nếu Q2 chọn giữ các component khung:
  - `react-markdown` 9→10 (bỏ prop `className`)
  - `react-dropzone` 14→20
  - `apexcharts` 4→8 + `react-apexcharts` 1→2 (đổi kiểu `ApexOptions`, đổi cách import)
  - `mui-one-time-password-input` 3→7 (peer MUI mới, nên làm sau Đợt 5)

  Không màn nào dùng các gói này, chỉ cần build và type-check qua.

### Đợt 8: TypeScript 5→7
- TS 7 là bản viết lại bằng Go: bỏ `baseUrl` (Đợt 0 đã thêm `paths`), bỏ target ES5 / `moduleResolution: node10`, và JS API cũ thay đổi.
- Rủi ro lớn: `typescript-eslint` và bước type-check của `next build` dựa vào JS API của TypeScript *(cần xác minh hai bên đã hỗ trợ TS 7 chưa)*.
- Đề xuất: lên **TS 6** trước (bản cầu nối, bật cảnh báo deprecated), còn TS 7 chờ đến khi `typescript-eslint` và Next hỗ trợ chính thức.
- Màn ảnh hưởng: không có (chỉ ảnh hưởng tooling).
- **Kết quả (2026-12-15):** `typescript` 5.9 → 6.0.3, ghim `~6.0` vì `typescript-eslint` 8.76 chỉ hỗ trợ `<6.1.0` (Q5: chưa lên TS 7). TS 6 báo lỗi `baseUrl` deprecated → bỏ `baseUrl`, dựa vào `paths` đã thêm ở Đợt 0; không dùng `ignoreDeprecations`. Không lỗi kiểu nào khác. Next 16.5 đã hỗ trợ TS 7 qua `tsc` CLI; còn chờ `typescript-eslint`.

## Câu hỏi cần duyệt (trả lời "Duyệt, dùng mặc định" để lấy hết mặc định)

1. **Thứ tự đợt**: theo thứ tự 0→8 như trên, mỗi đợt một PR? *Mặc định: có.*
2. **Component khung không màn nào dùng** (`chart`, `upload`, `markdown`, `RHFCode` và các gói `apexcharts`, `react-apexcharts`, `react-dropzone`, `react-markdown`, `rehype-*`, `remark-gfm`, `highlight.js`, `mui-one-time-password-input`): gỡ ở Đợt 0 hay giữ rồi nâng ở Đợt 7? *Mặc định: gỡ (lấy lại từ `core-fe` khi cần).*
3. **Gỡ `@microsoft/signalr`** ở Đợt 0? *Mặc định: gỡ.*
4. **ESLint 10**: nếu `eslint-plugin-import` / `eslint-plugin-react` chưa khai peer ESLint 10 thì làm sao? *Mặc định: giữ ESLint 9, chỉ nâng các plugin tương thích, ghi lại để quay lại sau.*
5. **TypeScript**: dừng ở TS 6, hay ép lên TS 7 ngay? *Mặc định: TS 6, chờ hệ sinh thái.*
6. **MUI**: nâng từng major 6→7→8→9 trong cùng một PR (mỗi major một commit), hay mỗi major một PR? *Mặc định: một PR, nhiều commit.*
7. **`@mui/lab`**: thay `LoadingButton` bằng `Button loading` rồi gỡ `@mui/lab`? *Mặc định: có.*
8. **`framer-motion` → `motion`**: đổi sang gói `motion` hay giữ tên `framer-motion`? *Mặc định: đổi sang `motion`.*
