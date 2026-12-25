let tell b = print_char (if b then 't' else 'f')
let sign n = print_char (if n < 0 then '<' else if n > 0 then '>' else '=')
let test (x, y) = tell (x = y); sign (compare x y)
let go values show pairs = List.iter (fun v -> print_int (show v)) values; List.iter test pairs

module M0_0 = struct type t = A0 end
module M0_1 = struct type t = A0 end
let () = M0_0.(go [A0] (function A0 -> 0) [A0, A0])
let () = M0_1.(go [A0] (function A0 -> 0) [A0, A0])
let () = print_newline ()

module M1_0 = struct type t = A1 end
module M1_1 = struct type t = A1 of int end
let () = M1_0.(go [A1] (function A1 -> 0) [A1, A1])
let () = M1_1.(go [A1 5] (function A1 n -> n + 0) [A1 1, A1 2])
let () = print_newline ()

module M2_0 = struct type t = A2 end
module M2_1 = struct type t = B2 end
let () = M2_0.(go [A2] (function A2 -> 0) [A2, A2])
let () = M2_1.(go [B2] (function B2 -> 0) [B2, B2])
let () = print_newline ()

module M3_0 = struct type t = A3 end
module M3_1 = struct type t = B3 of int end
let () = M3_0.(go [A3] (function A3 -> 0) [A3, A3])
let () = M3_1.(go [B3 5] (function B3 n -> n + 0) [B3 1, B3 2])
let () = print_newline ()

module M4_0 = struct type t = A4 end
module M4_1 = struct type t = A4 | B4 end
let () = M4_0.(go [A4] (function A4 -> 0) [A4, A4])
let () = M4_1.(go [A4; B4] (function A4 -> 0 | B4 -> 1) [A4, A4; A4, B4; B4, A4; B4, B4])
let () = print_newline ()

module M5_0 = struct type t = A5 end
module M5_1 = struct type t = A5 | B5 of int end
let () = M5_0.(go [A5] (function A5 -> 0) [A5, A5])
let () = M5_1.(go [A5; B5 5] (function A5 -> 0 | B5 n -> n + 1) [A5, A5; A5, B5 2; B5 1, A5; B5 1, B5 2])
let () = print_newline ()

module M6_0 = struct type t = A6 end
module M6_1 = struct type t = A6 of int | B6 end
let () = M6_0.(go [A6] (function A6 -> 0) [A6, A6])
let () = M6_1.(go [A6 5; B6] (function A6 n -> n + 0 | B6 -> 1) [A6 1, A6 2; A6 1, B6; B6, A6 2; B6, B6])
let () = print_newline ()

module M7_0 = struct type t = A7 end
module M7_1 = struct type t = A7 of int | B7 of int end
let () = M7_0.(go [A7] (function A7 -> 0) [A7, A7])
let () = M7_1.(go [A7 5; B7 5] (function A7 n -> n + 0 | B7 n -> n + 1) [A7 1, A7 2; A7 1, B7 2; B7 1, A7 2; B7 1, B7 2])
let () = print_newline ()

module M8_0 = struct type t = A8 end
module M8_1 = struct type t = B8 | A8 end
let () = M8_0.(go [A8] (function A8 -> 0) [A8, A8])
let () = M8_1.(go [B8; A8] (function B8 -> 0 | A8 -> 1) [B8, B8; B8, A8; A8, B8; A8, A8])
let () = print_newline ()

module M9_0 = struct type t = A9 end
module M9_1 = struct type t = B9 | A9 of int end
let () = M9_0.(go [A9] (function A9 -> 0) [A9, A9])
let () = M9_1.(go [B9; A9 5] (function B9 -> 0 | A9 n -> n + 1) [B9, B9; B9, A9 2; A9 1, B9; A9 1, A9 2])
let () = print_newline ()

module M10_0 = struct type t = A10 end
module M10_1 = struct type t = B10 of int | A10 end
let () = M10_0.(go [A10] (function A10 -> 0) [A10, A10])
let () = M10_1.(go [B10 5; A10] (function B10 n -> n + 0 | A10 -> 1) [B10 1, B10 2; B10 1, A10; A10, B10 2; A10, A10])
let () = print_newline ()

module M11_0 = struct type t = A11 end
module M11_1 = struct type t = B11 of int | A11 of int end
let () = M11_0.(go [A11] (function A11 -> 0) [A11, A11])
let () = M11_1.(go [B11 5; A11 5] (function B11 n -> n + 0 | A11 n -> n + 1) [B11 1, B11 2; B11 1, A11 2; A11 1, B11 2; A11 1, A11 2])
let () = print_newline ()

module M12_0 = struct type t = A12 end
module M12_1 = struct type t = B12 | C12 end
let () = M12_0.(go [A12] (function A12 -> 0) [A12, A12])
let () = M12_1.(go [B12; C12] (function B12 -> 0 | C12 -> 1) [B12, B12; B12, C12; C12, B12; C12, C12])
let () = print_newline ()

module M13_0 = struct type t = A13 end
module M13_1 = struct type t = B13 | C13 of int end
let () = M13_0.(go [A13] (function A13 -> 0) [A13, A13])
let () = M13_1.(go [B13; C13 5] (function B13 -> 0 | C13 n -> n + 1) [B13, B13; B13, C13 2; C13 1, B13; C13 1, C13 2])
let () = print_newline ()

module M14_0 = struct type t = A14 end
module M14_1 = struct type t = B14 of int | C14 end
let () = M14_0.(go [A14] (function A14 -> 0) [A14, A14])
let () = M14_1.(go [B14 5; C14] (function B14 n -> n + 0 | C14 -> 1) [B14 1, B14 2; B14 1, C14; C14, B14 2; C14, C14])
let () = print_newline ()

module M15_0 = struct type t = A15 end
module M15_1 = struct type t = B15 of int | C15 of int end
let () = M15_0.(go [A15] (function A15 -> 0) [A15, A15])
let () = M15_1.(go [B15 5; C15 5] (function B15 n -> n + 0 | C15 n -> n + 1) [B15 1, B15 2; B15 1, C15 2; C15 1, B15 2; C15 1, C15 2])
let () = print_newline ()

module M16_0 = struct type t = A16 end
module M16_1 = struct type t = A16 | B16 | C16 end
let () = M16_0.(go [A16] (function A16 -> 0) [A16, A16])
let () = M16_1.(go [A16; B16; C16] (function A16 -> 0 | B16 -> 1 | C16 -> 2) [A16, A16; A16, B16; A16, C16; B16, A16; B16, B16; B16, C16; C16, A16; C16, B16; C16, C16])
let () = print_newline ()

module M17_0 = struct type t = A17 end
module M17_1 = struct type t = A17 | B17 | C17 of int end
let () = M17_0.(go [A17] (function A17 -> 0) [A17, A17])
let () = M17_1.(go [A17; B17; C17 5] (function A17 -> 0 | B17 -> 1 | C17 n -> n + 2) [A17, A17; A17, B17; A17, C17 2; B17, A17; B17, B17; B17, C17 2; C17 1, A17; C17 1, B17; C17 1, C17 2])
let () = print_newline ()

module M18_0 = struct type t = A18 end
module M18_1 = struct type t = A18 | B18 of int | C18 end
let () = M18_0.(go [A18] (function A18 -> 0) [A18, A18])
let () = M18_1.(go [A18; B18 5; C18] (function A18 -> 0 | B18 n -> n + 1 | C18 -> 2) [A18, A18; A18, B18 2; A18, C18; B18 1, A18; B18 1, B18 2; B18 1, C18; C18, A18; C18, B18 2; C18, C18])
let () = print_newline ()

module M19_0 = struct type t = A19 end
module M19_1 = struct type t = A19 | B19 of int | C19 of int end
let () = M19_0.(go [A19] (function A19 -> 0) [A19, A19])
let () = M19_1.(go [A19; B19 5; C19 5] (function A19 -> 0 | B19 n -> n + 1 | C19 n -> n + 2) [A19, A19; A19, B19 2; A19, C19 2; B19 1, A19; B19 1, B19 2; B19 1, C19 2; C19 1, A19; C19 1, B19 2; C19 1, C19 2])
let () = print_newline ()

module M20_0 = struct type t = A20 end
module M20_1 = struct type t = A20 of int | B20 | C20 end
let () = M20_0.(go [A20] (function A20 -> 0) [A20, A20])
let () = M20_1.(go [A20 5; B20; C20] (function A20 n -> n + 0 | B20 -> 1 | C20 -> 2) [A20 1, A20 2; A20 1, B20; A20 1, C20; B20, A20 2; B20, B20; B20, C20; C20, A20 2; C20, B20; C20, C20])
let () = print_newline ()

module M21_0 = struct type t = A21 end
module M21_1 = struct type t = A21 of int | B21 | C21 of int end
let () = M21_0.(go [A21] (function A21 -> 0) [A21, A21])
let () = M21_1.(go [A21 5; B21; C21 5] (function A21 n -> n + 0 | B21 -> 1 | C21 n -> n + 2) [A21 1, A21 2; A21 1, B21; A21 1, C21 2; B21, A21 2; B21, B21; B21, C21 2; C21 1, A21 2; C21 1, B21; C21 1, C21 2])
let () = print_newline ()

module M22_0 = struct type t = A22 end
module M22_1 = struct type t = A22 of int | B22 of int | C22 end
let () = M22_0.(go [A22] (function A22 -> 0) [A22, A22])
let () = M22_1.(go [A22 5; B22 5; C22] (function A22 n -> n + 0 | B22 n -> n + 1 | C22 -> 2) [A22 1, A22 2; A22 1, B22 2; A22 1, C22; B22 1, A22 2; B22 1, B22 2; B22 1, C22; C22, A22 2; C22, B22 2; C22, C22])
let () = print_newline ()

module M23_0 = struct type t = A23 end
module M23_1 = struct type t = A23 of int | B23 of int | C23 of int end
let () = M23_0.(go [A23] (function A23 -> 0) [A23, A23])
let () = M23_1.(go [A23 5; B23 5; C23 5] (function A23 n -> n + 0 | B23 n -> n + 1 | C23 n -> n + 2) [A23 1, A23 2; A23 1, B23 2; A23 1, C23 2; B23 1, A23 2; B23 1, B23 2; B23 1, C23 2; C23 1, A23 2; C23 1, B23 2; C23 1, C23 2])
let () = print_newline ()

module M24_0 = struct type t = A24 end
module M24_1 = struct type t = B24 | A24 | C24 end
let () = M24_0.(go [A24] (function A24 -> 0) [A24, A24])
let () = M24_1.(go [B24; A24; C24] (function B24 -> 0 | A24 -> 1 | C24 -> 2) [B24, B24; B24, A24; B24, C24; A24, B24; A24, A24; A24, C24; C24, B24; C24, A24; C24, C24])
let () = print_newline ()

module M25_0 = struct type t = A25 end
module M25_1 = struct type t = B25 | A25 | C25 of int end
let () = M25_0.(go [A25] (function A25 -> 0) [A25, A25])
let () = M25_1.(go [B25; A25; C25 5] (function B25 -> 0 | A25 -> 1 | C25 n -> n + 2) [B25, B25; B25, A25; B25, C25 2; A25, B25; A25, A25; A25, C25 2; C25 1, B25; C25 1, A25; C25 1, C25 2])
let () = print_newline ()

module M26_0 = struct type t = A26 end
module M26_1 = struct type t = B26 | A26 of int | C26 end
let () = M26_0.(go [A26] (function A26 -> 0) [A26, A26])
let () = M26_1.(go [B26; A26 5; C26] (function B26 -> 0 | A26 n -> n + 1 | C26 -> 2) [B26, B26; B26, A26 2; B26, C26; A26 1, B26; A26 1, A26 2; A26 1, C26; C26, B26; C26, A26 2; C26, C26])
let () = print_newline ()

module M27_0 = struct type t = A27 end
module M27_1 = struct type t = B27 | A27 of int | C27 of int end
let () = M27_0.(go [A27] (function A27 -> 0) [A27, A27])
let () = M27_1.(go [B27; A27 5; C27 5] (function B27 -> 0 | A27 n -> n + 1 | C27 n -> n + 2) [B27, B27; B27, A27 2; B27, C27 2; A27 1, B27; A27 1, A27 2; A27 1, C27 2; C27 1, B27; C27 1, A27 2; C27 1, C27 2])
let () = print_newline ()

module M28_0 = struct type t = A28 end
module M28_1 = struct type t = B28 of int | A28 | C28 end
let () = M28_0.(go [A28] (function A28 -> 0) [A28, A28])
let () = M28_1.(go [B28 5; A28; C28] (function B28 n -> n + 0 | A28 -> 1 | C28 -> 2) [B28 1, B28 2; B28 1, A28; B28 1, C28; A28, B28 2; A28, A28; A28, C28; C28, B28 2; C28, A28; C28, C28])
let () = print_newline ()

module M29_0 = struct type t = A29 end
module M29_1 = struct type t = B29 of int | A29 | C29 of int end
let () = M29_0.(go [A29] (function A29 -> 0) [A29, A29])
let () = M29_1.(go [B29 5; A29; C29 5] (function B29 n -> n + 0 | A29 -> 1 | C29 n -> n + 2) [B29 1, B29 2; B29 1, A29; B29 1, C29 2; A29, B29 2; A29, A29; A29, C29 2; C29 1, B29 2; C29 1, A29; C29 1, C29 2])
let () = print_newline ()

module M30_0 = struct type t = A30 end
module M30_1 = struct type t = B30 of int | A30 of int | C30 end
let () = M30_0.(go [A30] (function A30 -> 0) [A30, A30])
let () = M30_1.(go [B30 5; A30 5; C30] (function B30 n -> n + 0 | A30 n -> n + 1 | C30 -> 2) [B30 1, B30 2; B30 1, A30 2; B30 1, C30; A30 1, B30 2; A30 1, A30 2; A30 1, C30; C30, B30 2; C30, A30 2; C30, C30])
let () = print_newline ()

module M31_0 = struct type t = A31 end
module M31_1 = struct type t = B31 of int | A31 of int | C31 of int end
let () = M31_0.(go [A31] (function A31 -> 0) [A31, A31])
let () = M31_1.(go [B31 5; A31 5; C31 5] (function B31 n -> n + 0 | A31 n -> n + 1 | C31 n -> n + 2) [B31 1, B31 2; B31 1, A31 2; B31 1, C31 2; A31 1, B31 2; A31 1, A31 2; A31 1, C31 2; C31 1, B31 2; C31 1, A31 2; C31 1, C31 2])
let () = print_newline ()

module M32_0 = struct type t = A32 end
module M32_1 = struct type t = B32 | C32 | A32 end
let () = M32_0.(go [A32] (function A32 -> 0) [A32, A32])
let () = M32_1.(go [B32; C32; A32] (function B32 -> 0 | C32 -> 1 | A32 -> 2) [B32, B32; B32, C32; B32, A32; C32, B32; C32, C32; C32, A32; A32, B32; A32, C32; A32, A32])
let () = print_newline ()

module M33_0 = struct type t = A33 end
module M33_1 = struct type t = B33 | C33 | A33 of int end
let () = M33_0.(go [A33] (function A33 -> 0) [A33, A33])
let () = M33_1.(go [B33; C33; A33 5] (function B33 -> 0 | C33 -> 1 | A33 n -> n + 2) [B33, B33; B33, C33; B33, A33 2; C33, B33; C33, C33; C33, A33 2; A33 1, B33; A33 1, C33; A33 1, A33 2])
let () = print_newline ()

module M34_0 = struct type t = A34 end
module M34_1 = struct type t = B34 | C34 of int | A34 end
let () = M34_0.(go [A34] (function A34 -> 0) [A34, A34])
let () = M34_1.(go [B34; C34 5; A34] (function B34 -> 0 | C34 n -> n + 1 | A34 -> 2) [B34, B34; B34, C34 2; B34, A34; C34 1, B34; C34 1, C34 2; C34 1, A34; A34, B34; A34, C34 2; A34, A34])
let () = print_newline ()

module M35_0 = struct type t = A35 end
module M35_1 = struct type t = B35 | C35 of int | A35 of int end
let () = M35_0.(go [A35] (function A35 -> 0) [A35, A35])
let () = M35_1.(go [B35; C35 5; A35 5] (function B35 -> 0 | C35 n -> n + 1 | A35 n -> n + 2) [B35, B35; B35, C35 2; B35, A35 2; C35 1, B35; C35 1, C35 2; C35 1, A35 2; A35 1, B35; A35 1, C35 2; A35 1, A35 2])
let () = print_newline ()

module M36_0 = struct type t = A36 end
module M36_1 = struct type t = B36 of int | C36 | A36 end
let () = M36_0.(go [A36] (function A36 -> 0) [A36, A36])
let () = M36_1.(go [B36 5; C36; A36] (function B36 n -> n + 0 | C36 -> 1 | A36 -> 2) [B36 1, B36 2; B36 1, C36; B36 1, A36; C36, B36 2; C36, C36; C36, A36; A36, B36 2; A36, C36; A36, A36])
let () = print_newline ()

module M37_0 = struct type t = A37 end
module M37_1 = struct type t = B37 of int | C37 | A37 of int end
let () = M37_0.(go [A37] (function A37 -> 0) [A37, A37])
let () = M37_1.(go [B37 5; C37; A37 5] (function B37 n -> n + 0 | C37 -> 1 | A37 n -> n + 2) [B37 1, B37 2; B37 1, C37; B37 1, A37 2; C37, B37 2; C37, C37; C37, A37 2; A37 1, B37 2; A37 1, C37; A37 1, A37 2])
let () = print_newline ()

module M38_0 = struct type t = A38 end
module M38_1 = struct type t = B38 of int | C38 of int | A38 end
let () = M38_0.(go [A38] (function A38 -> 0) [A38, A38])
let () = M38_1.(go [B38 5; C38 5; A38] (function B38 n -> n + 0 | C38 n -> n + 1 | A38 -> 2) [B38 1, B38 2; B38 1, C38 2; B38 1, A38; C38 1, B38 2; C38 1, C38 2; C38 1, A38; A38, B38 2; A38, C38 2; A38, A38])
let () = print_newline ()

module M39_0 = struct type t = A39 end
module M39_1 = struct type t = B39 of int | C39 of int | A39 of int end
let () = M39_0.(go [A39] (function A39 -> 0) [A39, A39])
let () = M39_1.(go [B39 5; C39 5; A39 5] (function B39 n -> n + 0 | C39 n -> n + 1 | A39 n -> n + 2) [B39 1, B39 2; B39 1, C39 2; B39 1, A39 2; C39 1, B39 2; C39 1, C39 2; C39 1, A39 2; A39 1, B39 2; A39 1, C39 2; A39 1, A39 2])
let () = print_newline ()

module M40_0 = struct type t = A40 of int end
module M40_1 = struct type t = A40 end
let () = M40_0.(go [A40 5] (function A40 n -> n + 0) [A40 1, A40 2])
let () = M40_1.(go [A40] (function A40 -> 0) [A40, A40])
let () = print_newline ()

module M41_0 = struct type t = A41 of int end
module M41_1 = struct type t = A41 of int end
let () = M41_0.(go [A41 5] (function A41 n -> n + 0) [A41 1, A41 2])
let () = M41_1.(go [A41 5] (function A41 n -> n + 0) [A41 1, A41 2])
let () = print_newline ()

module M42_0 = struct type t = A42 of int end
module M42_1 = struct type t = B42 end
let () = M42_0.(go [A42 5] (function A42 n -> n + 0) [A42 1, A42 2])
let () = M42_1.(go [B42] (function B42 -> 0) [B42, B42])
let () = print_newline ()

module M43_0 = struct type t = A43 of int end
module M43_1 = struct type t = B43 of int end
let () = M43_0.(go [A43 5] (function A43 n -> n + 0) [A43 1, A43 2])
let () = M43_1.(go [B43 5] (function B43 n -> n + 0) [B43 1, B43 2])
let () = print_newline ()

module M44_0 = struct type t = A44 of int end
module M44_1 = struct type t = A44 | B44 end
let () = M44_0.(go [A44 5] (function A44 n -> n + 0) [A44 1, A44 2])
let () = M44_1.(go [A44; B44] (function A44 -> 0 | B44 -> 1) [A44, A44; A44, B44; B44, A44; B44, B44])
let () = print_newline ()

module M45_0 = struct type t = A45 of int end
module M45_1 = struct type t = A45 | B45 of int end
let () = M45_0.(go [A45 5] (function A45 n -> n + 0) [A45 1, A45 2])
let () = M45_1.(go [A45; B45 5] (function A45 -> 0 | B45 n -> n + 1) [A45, A45; A45, B45 2; B45 1, A45; B45 1, B45 2])
let () = print_newline ()

module M46_0 = struct type t = A46 of int end
module M46_1 = struct type t = A46 of int | B46 end
let () = M46_0.(go [A46 5] (function A46 n -> n + 0) [A46 1, A46 2])
let () = M46_1.(go [A46 5; B46] (function A46 n -> n + 0 | B46 -> 1) [A46 1, A46 2; A46 1, B46; B46, A46 2; B46, B46])
let () = print_newline ()

module M47_0 = struct type t = A47 of int end
module M47_1 = struct type t = A47 of int | B47 of int end
let () = M47_0.(go [A47 5] (function A47 n -> n + 0) [A47 1, A47 2])
let () = M47_1.(go [A47 5; B47 5] (function A47 n -> n + 0 | B47 n -> n + 1) [A47 1, A47 2; A47 1, B47 2; B47 1, A47 2; B47 1, B47 2])
let () = print_newline ()

module M48_0 = struct type t = A48 of int end
module M48_1 = struct type t = B48 | A48 end
let () = M48_0.(go [A48 5] (function A48 n -> n + 0) [A48 1, A48 2])
let () = M48_1.(go [B48; A48] (function B48 -> 0 | A48 -> 1) [B48, B48; B48, A48; A48, B48; A48, A48])
let () = print_newline ()

module M49_0 = struct type t = A49 of int end
module M49_1 = struct type t = B49 | A49 of int end
let () = M49_0.(go [A49 5] (function A49 n -> n + 0) [A49 1, A49 2])
let () = M49_1.(go [B49; A49 5] (function B49 -> 0 | A49 n -> n + 1) [B49, B49; B49, A49 2; A49 1, B49; A49 1, A49 2])
let () = print_newline ()

module M50_0 = struct type t = A50 of int end
module M50_1 = struct type t = B50 of int | A50 end
let () = M50_0.(go [A50 5] (function A50 n -> n + 0) [A50 1, A50 2])
let () = M50_1.(go [B50 5; A50] (function B50 n -> n + 0 | A50 -> 1) [B50 1, B50 2; B50 1, A50; A50, B50 2; A50, A50])
let () = print_newline ()

module M51_0 = struct type t = A51 of int end
module M51_1 = struct type t = B51 of int | A51 of int end
let () = M51_0.(go [A51 5] (function A51 n -> n + 0) [A51 1, A51 2])
let () = M51_1.(go [B51 5; A51 5] (function B51 n -> n + 0 | A51 n -> n + 1) [B51 1, B51 2; B51 1, A51 2; A51 1, B51 2; A51 1, A51 2])
let () = print_newline ()

module M52_0 = struct type t = A52 of int end
module M52_1 = struct type t = B52 | C52 end
let () = M52_0.(go [A52 5] (function A52 n -> n + 0) [A52 1, A52 2])
let () = M52_1.(go [B52; C52] (function B52 -> 0 | C52 -> 1) [B52, B52; B52, C52; C52, B52; C52, C52])
let () = print_newline ()

module M53_0 = struct type t = A53 of int end
module M53_1 = struct type t = B53 | C53 of int end
let () = M53_0.(go [A53 5] (function A53 n -> n + 0) [A53 1, A53 2])
let () = M53_1.(go [B53; C53 5] (function B53 -> 0 | C53 n -> n + 1) [B53, B53; B53, C53 2; C53 1, B53; C53 1, C53 2])
let () = print_newline ()

module M54_0 = struct type t = A54 of int end
module M54_1 = struct type t = B54 of int | C54 end
let () = M54_0.(go [A54 5] (function A54 n -> n + 0) [A54 1, A54 2])
let () = M54_1.(go [B54 5; C54] (function B54 n -> n + 0 | C54 -> 1) [B54 1, B54 2; B54 1, C54; C54, B54 2; C54, C54])
let () = print_newline ()

module M55_0 = struct type t = A55 of int end
module M55_1 = struct type t = B55 of int | C55 of int end
let () = M55_0.(go [A55 5] (function A55 n -> n + 0) [A55 1, A55 2])
let () = M55_1.(go [B55 5; C55 5] (function B55 n -> n + 0 | C55 n -> n + 1) [B55 1, B55 2; B55 1, C55 2; C55 1, B55 2; C55 1, C55 2])
let () = print_newline ()

module M56_0 = struct type t = A56 of int end
module M56_1 = struct type t = A56 | B56 | C56 end
let () = M56_0.(go [A56 5] (function A56 n -> n + 0) [A56 1, A56 2])
let () = M56_1.(go [A56; B56; C56] (function A56 -> 0 | B56 -> 1 | C56 -> 2) [A56, A56; A56, B56; A56, C56; B56, A56; B56, B56; B56, C56; C56, A56; C56, B56; C56, C56])
let () = print_newline ()

module M57_0 = struct type t = A57 of int end
module M57_1 = struct type t = A57 | B57 | C57 of int end
let () = M57_0.(go [A57 5] (function A57 n -> n + 0) [A57 1, A57 2])
let () = M57_1.(go [A57; B57; C57 5] (function A57 -> 0 | B57 -> 1 | C57 n -> n + 2) [A57, A57; A57, B57; A57, C57 2; B57, A57; B57, B57; B57, C57 2; C57 1, A57; C57 1, B57; C57 1, C57 2])
let () = print_newline ()

module M58_0 = struct type t = A58 of int end
module M58_1 = struct type t = A58 | B58 of int | C58 end
let () = M58_0.(go [A58 5] (function A58 n -> n + 0) [A58 1, A58 2])
let () = M58_1.(go [A58; B58 5; C58] (function A58 -> 0 | B58 n -> n + 1 | C58 -> 2) [A58, A58; A58, B58 2; A58, C58; B58 1, A58; B58 1, B58 2; B58 1, C58; C58, A58; C58, B58 2; C58, C58])
let () = print_newline ()

module M59_0 = struct type t = A59 of int end
module M59_1 = struct type t = A59 | B59 of int | C59 of int end
let () = M59_0.(go [A59 5] (function A59 n -> n + 0) [A59 1, A59 2])
let () = M59_1.(go [A59; B59 5; C59 5] (function A59 -> 0 | B59 n -> n + 1 | C59 n -> n + 2) [A59, A59; A59, B59 2; A59, C59 2; B59 1, A59; B59 1, B59 2; B59 1, C59 2; C59 1, A59; C59 1, B59 2; C59 1, C59 2])
let () = print_newline ()

module M60_0 = struct type t = A60 of int end
module M60_1 = struct type t = A60 of int | B60 | C60 end
let () = M60_0.(go [A60 5] (function A60 n -> n + 0) [A60 1, A60 2])
let () = M60_1.(go [A60 5; B60; C60] (function A60 n -> n + 0 | B60 -> 1 | C60 -> 2) [A60 1, A60 2; A60 1, B60; A60 1, C60; B60, A60 2; B60, B60; B60, C60; C60, A60 2; C60, B60; C60, C60])
let () = print_newline ()

module M61_0 = struct type t = A61 of int end
module M61_1 = struct type t = A61 of int | B61 | C61 of int end
let () = M61_0.(go [A61 5] (function A61 n -> n + 0) [A61 1, A61 2])
let () = M61_1.(go [A61 5; B61; C61 5] (function A61 n -> n + 0 | B61 -> 1 | C61 n -> n + 2) [A61 1, A61 2; A61 1, B61; A61 1, C61 2; B61, A61 2; B61, B61; B61, C61 2; C61 1, A61 2; C61 1, B61; C61 1, C61 2])
let () = print_newline ()

module M62_0 = struct type t = A62 of int end
module M62_1 = struct type t = A62 of int | B62 of int | C62 end
let () = M62_0.(go [A62 5] (function A62 n -> n + 0) [A62 1, A62 2])
let () = M62_1.(go [A62 5; B62 5; C62] (function A62 n -> n + 0 | B62 n -> n + 1 | C62 -> 2) [A62 1, A62 2; A62 1, B62 2; A62 1, C62; B62 1, A62 2; B62 1, B62 2; B62 1, C62; C62, A62 2; C62, B62 2; C62, C62])
let () = print_newline ()

module M63_0 = struct type t = A63 of int end
module M63_1 = struct type t = A63 of int | B63 of int | C63 of int end
let () = M63_0.(go [A63 5] (function A63 n -> n + 0) [A63 1, A63 2])
let () = M63_1.(go [A63 5; B63 5; C63 5] (function A63 n -> n + 0 | B63 n -> n + 1 | C63 n -> n + 2) [A63 1, A63 2; A63 1, B63 2; A63 1, C63 2; B63 1, A63 2; B63 1, B63 2; B63 1, C63 2; C63 1, A63 2; C63 1, B63 2; C63 1, C63 2])
let () = print_newline ()

module M64_0 = struct type t = A64 of int end
module M64_1 = struct type t = B64 | A64 | C64 end
let () = M64_0.(go [A64 5] (function A64 n -> n + 0) [A64 1, A64 2])
let () = M64_1.(go [B64; A64; C64] (function B64 -> 0 | A64 -> 1 | C64 -> 2) [B64, B64; B64, A64; B64, C64; A64, B64; A64, A64; A64, C64; C64, B64; C64, A64; C64, C64])
let () = print_newline ()

module M65_0 = struct type t = A65 of int end
module M65_1 = struct type t = B65 | A65 | C65 of int end
let () = M65_0.(go [A65 5] (function A65 n -> n + 0) [A65 1, A65 2])
let () = M65_1.(go [B65; A65; C65 5] (function B65 -> 0 | A65 -> 1 | C65 n -> n + 2) [B65, B65; B65, A65; B65, C65 2; A65, B65; A65, A65; A65, C65 2; C65 1, B65; C65 1, A65; C65 1, C65 2])
let () = print_newline ()

module M66_0 = struct type t = A66 of int end
module M66_1 = struct type t = B66 | A66 of int | C66 end
let () = M66_0.(go [A66 5] (function A66 n -> n + 0) [A66 1, A66 2])
let () = M66_1.(go [B66; A66 5; C66] (function B66 -> 0 | A66 n -> n + 1 | C66 -> 2) [B66, B66; B66, A66 2; B66, C66; A66 1, B66; A66 1, A66 2; A66 1, C66; C66, B66; C66, A66 2; C66, C66])
let () = print_newline ()

module M67_0 = struct type t = A67 of int end
module M67_1 = struct type t = B67 | A67 of int | C67 of int end
let () = M67_0.(go [A67 5] (function A67 n -> n + 0) [A67 1, A67 2])
let () = M67_1.(go [B67; A67 5; C67 5] (function B67 -> 0 | A67 n -> n + 1 | C67 n -> n + 2) [B67, B67; B67, A67 2; B67, C67 2; A67 1, B67; A67 1, A67 2; A67 1, C67 2; C67 1, B67; C67 1, A67 2; C67 1, C67 2])
let () = print_newline ()

module M68_0 = struct type t = A68 of int end
module M68_1 = struct type t = B68 of int | A68 | C68 end
let () = M68_0.(go [A68 5] (function A68 n -> n + 0) [A68 1, A68 2])
let () = M68_1.(go [B68 5; A68; C68] (function B68 n -> n + 0 | A68 -> 1 | C68 -> 2) [B68 1, B68 2; B68 1, A68; B68 1, C68; A68, B68 2; A68, A68; A68, C68; C68, B68 2; C68, A68; C68, C68])
let () = print_newline ()

module M69_0 = struct type t = A69 of int end
module M69_1 = struct type t = B69 of int | A69 | C69 of int end
let () = M69_0.(go [A69 5] (function A69 n -> n + 0) [A69 1, A69 2])
let () = M69_1.(go [B69 5; A69; C69 5] (function B69 n -> n + 0 | A69 -> 1 | C69 n -> n + 2) [B69 1, B69 2; B69 1, A69; B69 1, C69 2; A69, B69 2; A69, A69; A69, C69 2; C69 1, B69 2; C69 1, A69; C69 1, C69 2])
let () = print_newline ()

module M70_0 = struct type t = A70 of int end
module M70_1 = struct type t = B70 of int | A70 of int | C70 end
let () = M70_0.(go [A70 5] (function A70 n -> n + 0) [A70 1, A70 2])
let () = M70_1.(go [B70 5; A70 5; C70] (function B70 n -> n + 0 | A70 n -> n + 1 | C70 -> 2) [B70 1, B70 2; B70 1, A70 2; B70 1, C70; A70 1, B70 2; A70 1, A70 2; A70 1, C70; C70, B70 2; C70, A70 2; C70, C70])
let () = print_newline ()

module M71_0 = struct type t = A71 of int end
module M71_1 = struct type t = B71 of int | A71 of int | C71 of int end
let () = M71_0.(go [A71 5] (function A71 n -> n + 0) [A71 1, A71 2])
let () = M71_1.(go [B71 5; A71 5; C71 5] (function B71 n -> n + 0 | A71 n -> n + 1 | C71 n -> n + 2) [B71 1, B71 2; B71 1, A71 2; B71 1, C71 2; A71 1, B71 2; A71 1, A71 2; A71 1, C71 2; C71 1, B71 2; C71 1, A71 2; C71 1, C71 2])
let () = print_newline ()

module M72_0 = struct type t = A72 of int end
module M72_1 = struct type t = B72 | C72 | A72 end
let () = M72_0.(go [A72 5] (function A72 n -> n + 0) [A72 1, A72 2])
let () = M72_1.(go [B72; C72; A72] (function B72 -> 0 | C72 -> 1 | A72 -> 2) [B72, B72; B72, C72; B72, A72; C72, B72; C72, C72; C72, A72; A72, B72; A72, C72; A72, A72])
let () = print_newline ()

module M73_0 = struct type t = A73 of int end
module M73_1 = struct type t = B73 | C73 | A73 of int end
let () = M73_0.(go [A73 5] (function A73 n -> n + 0) [A73 1, A73 2])
let () = M73_1.(go [B73; C73; A73 5] (function B73 -> 0 | C73 -> 1 | A73 n -> n + 2) [B73, B73; B73, C73; B73, A73 2; C73, B73; C73, C73; C73, A73 2; A73 1, B73; A73 1, C73; A73 1, A73 2])
let () = print_newline ()

module M74_0 = struct type t = A74 of int end
module M74_1 = struct type t = B74 | C74 of int | A74 end
let () = M74_0.(go [A74 5] (function A74 n -> n + 0) [A74 1, A74 2])
let () = M74_1.(go [B74; C74 5; A74] (function B74 -> 0 | C74 n -> n + 1 | A74 -> 2) [B74, B74; B74, C74 2; B74, A74; C74 1, B74; C74 1, C74 2; C74 1, A74; A74, B74; A74, C74 2; A74, A74])
let () = print_newline ()

module M75_0 = struct type t = A75 of int end
module M75_1 = struct type t = B75 | C75 of int | A75 of int end
let () = M75_0.(go [A75 5] (function A75 n -> n + 0) [A75 1, A75 2])
let () = M75_1.(go [B75; C75 5; A75 5] (function B75 -> 0 | C75 n -> n + 1 | A75 n -> n + 2) [B75, B75; B75, C75 2; B75, A75 2; C75 1, B75; C75 1, C75 2; C75 1, A75 2; A75 1, B75; A75 1, C75 2; A75 1, A75 2])
let () = print_newline ()

module M76_0 = struct type t = A76 of int end
module M76_1 = struct type t = B76 of int | C76 | A76 end
let () = M76_0.(go [A76 5] (function A76 n -> n + 0) [A76 1, A76 2])
let () = M76_1.(go [B76 5; C76; A76] (function B76 n -> n + 0 | C76 -> 1 | A76 -> 2) [B76 1, B76 2; B76 1, C76; B76 1, A76; C76, B76 2; C76, C76; C76, A76; A76, B76 2; A76, C76; A76, A76])
let () = print_newline ()

module M77_0 = struct type t = A77 of int end
module M77_1 = struct type t = B77 of int | C77 | A77 of int end
let () = M77_0.(go [A77 5] (function A77 n -> n + 0) [A77 1, A77 2])
let () = M77_1.(go [B77 5; C77; A77 5] (function B77 n -> n + 0 | C77 -> 1 | A77 n -> n + 2) [B77 1, B77 2; B77 1, C77; B77 1, A77 2; C77, B77 2; C77, C77; C77, A77 2; A77 1, B77 2; A77 1, C77; A77 1, A77 2])
let () = print_newline ()

module M78_0 = struct type t = A78 of int end
module M78_1 = struct type t = B78 of int | C78 of int | A78 end
let () = M78_0.(go [A78 5] (function A78 n -> n + 0) [A78 1, A78 2])
let () = M78_1.(go [B78 5; C78 5; A78] (function B78 n -> n + 0 | C78 n -> n + 1 | A78 -> 2) [B78 1, B78 2; B78 1, C78 2; B78 1, A78; C78 1, B78 2; C78 1, C78 2; C78 1, A78; A78, B78 2; A78, C78 2; A78, A78])
let () = print_newline ()

module M79_0 = struct type t = A79 of int end
module M79_1 = struct type t = B79 of int | C79 of int | A79 of int end
let () = M79_0.(go [A79 5] (function A79 n -> n + 0) [A79 1, A79 2])
let () = M79_1.(go [B79 5; C79 5; A79 5] (function B79 n -> n + 0 | C79 n -> n + 1 | A79 n -> n + 2) [B79 1, B79 2; B79 1, C79 2; B79 1, A79 2; C79 1, B79 2; C79 1, C79 2; C79 1, A79 2; A79 1, B79 2; A79 1, C79 2; A79 1, A79 2])
let () = print_newline ()

module M80_0 = struct type t = A80 | B80 end
module M80_1 = struct type t = A80 end
let () = M80_0.(go [A80; B80] (function A80 -> 0 | B80 -> 1) [A80, A80; A80, B80; B80, A80; B80, B80])
let () = M80_1.(go [A80] (function A80 -> 0) [A80, A80])
let () = print_newline ()

module M81_0 = struct type t = A81 | B81 end
module M81_1 = struct type t = A81 of int end
let () = M81_0.(go [A81; B81] (function A81 -> 0 | B81 -> 1) [A81, A81; A81, B81; B81, A81; B81, B81])
let () = M81_1.(go [A81 5] (function A81 n -> n + 0) [A81 1, A81 2])
let () = print_newline ()

module M82_0 = struct type t = A82 | B82 end
module M82_1 = struct type t = B82 end
let () = M82_0.(go [A82; B82] (function A82 -> 0 | B82 -> 1) [A82, A82; A82, B82; B82, A82; B82, B82])
let () = M82_1.(go [B82] (function B82 -> 0) [B82, B82])
let () = print_newline ()

module M83_0 = struct type t = A83 | B83 end
module M83_1 = struct type t = B83 of int end
let () = M83_0.(go [A83; B83] (function A83 -> 0 | B83 -> 1) [A83, A83; A83, B83; B83, A83; B83, B83])
let () = M83_1.(go [B83 5] (function B83 n -> n + 0) [B83 1, B83 2])
let () = print_newline ()

module M84_0 = struct type t = A84 | B84 end
module M84_1 = struct type t = C84 end
let () = M84_0.(go [A84; B84] (function A84 -> 0 | B84 -> 1) [A84, A84; A84, B84; B84, A84; B84, B84])
let () = M84_1.(go [C84] (function C84 -> 0) [C84, C84])
let () = print_newline ()

module M85_0 = struct type t = A85 | B85 end
module M85_1 = struct type t = C85 of int end
let () = M85_0.(go [A85; B85] (function A85 -> 0 | B85 -> 1) [A85, A85; A85, B85; B85, A85; B85, B85])
let () = M85_1.(go [C85 5] (function C85 n -> n + 0) [C85 1, C85 2])
let () = print_newline ()

module M86_0 = struct type t = A86 | B86 end
module M86_1 = struct type t = A86 | B86 end
let () = M86_0.(go [A86; B86] (function A86 -> 0 | B86 -> 1) [A86, A86; A86, B86; B86, A86; B86, B86])
let () = M86_1.(go [A86; B86] (function A86 -> 0 | B86 -> 1) [A86, A86; A86, B86; B86, A86; B86, B86])
let () = print_newline ()

module M87_0 = struct type t = A87 | B87 end
module M87_1 = struct type t = A87 | B87 of int end
let () = M87_0.(go [A87; B87] (function A87 -> 0 | B87 -> 1) [A87, A87; A87, B87; B87, A87; B87, B87])
let () = M87_1.(go [A87; B87 5] (function A87 -> 0 | B87 n -> n + 1) [A87, A87; A87, B87 2; B87 1, A87; B87 1, B87 2])
let () = print_newline ()

module M88_0 = struct type t = A88 | B88 end
module M88_1 = struct type t = A88 of int | B88 end
let () = M88_0.(go [A88; B88] (function A88 -> 0 | B88 -> 1) [A88, A88; A88, B88; B88, A88; B88, B88])
let () = M88_1.(go [A88 5; B88] (function A88 n -> n + 0 | B88 -> 1) [A88 1, A88 2; A88 1, B88; B88, A88 2; B88, B88])
let () = print_newline ()

module M89_0 = struct type t = A89 | B89 end
module M89_1 = struct type t = A89 of int | B89 of int end
let () = M89_0.(go [A89; B89] (function A89 -> 0 | B89 -> 1) [A89, A89; A89, B89; B89, A89; B89, B89])
let () = M89_1.(go [A89 5; B89 5] (function A89 n -> n + 0 | B89 n -> n + 1) [A89 1, A89 2; A89 1, B89 2; B89 1, A89 2; B89 1, B89 2])
let () = print_newline ()

module M90_0 = struct type t = A90 | B90 end
module M90_1 = struct type t = A90 | C90 end
let () = M90_0.(go [A90; B90] (function A90 -> 0 | B90 -> 1) [A90, A90; A90, B90; B90, A90; B90, B90])
let () = M90_1.(go [A90; C90] (function A90 -> 0 | C90 -> 1) [A90, A90; A90, C90; C90, A90; C90, C90])
let () = print_newline ()

module M91_0 = struct type t = A91 | B91 end
module M91_1 = struct type t = A91 | C91 of int end
let () = M91_0.(go [A91; B91] (function A91 -> 0 | B91 -> 1) [A91, A91; A91, B91; B91, A91; B91, B91])
let () = M91_1.(go [A91; C91 5] (function A91 -> 0 | C91 n -> n + 1) [A91, A91; A91, C91 2; C91 1, A91; C91 1, C91 2])
let () = print_newline ()

module M92_0 = struct type t = A92 | B92 end
module M92_1 = struct type t = A92 of int | C92 end
let () = M92_0.(go [A92; B92] (function A92 -> 0 | B92 -> 1) [A92, A92; A92, B92; B92, A92; B92, B92])
let () = M92_1.(go [A92 5; C92] (function A92 n -> n + 0 | C92 -> 1) [A92 1, A92 2; A92 1, C92; C92, A92 2; C92, C92])
let () = print_newline ()

module M93_0 = struct type t = A93 | B93 end
module M93_1 = struct type t = A93 of int | C93 of int end
let () = M93_0.(go [A93; B93] (function A93 -> 0 | B93 -> 1) [A93, A93; A93, B93; B93, A93; B93, B93])
let () = M93_1.(go [A93 5; C93 5] (function A93 n -> n + 0 | C93 n -> n + 1) [A93 1, A93 2; A93 1, C93 2; C93 1, A93 2; C93 1, C93 2])
let () = print_newline ()

module M94_0 = struct type t = A94 | B94 end
module M94_1 = struct type t = B94 | A94 end
let () = M94_0.(go [A94; B94] (function A94 -> 0 | B94 -> 1) [A94, A94; B94, B94])
let () = M94_1.(go [B94; A94] (function B94 -> 0 | A94 -> 1) [B94, B94; A94, A94])
let () = print_newline ()

module M95_0 = struct type t = A95 | B95 end
module M95_1 = struct type t = B95 | A95 of int end
let () = M95_0.(go [A95; B95] (function A95 -> 0 | B95 -> 1) [A95, A95; A95, B95; B95, A95; B95, B95])
let () = M95_1.(go [B95; A95 5] (function B95 -> 0 | A95 n -> n + 1) [B95, B95; B95, A95 2; A95 1, B95; A95 1, A95 2])
let () = print_newline ()

module M96_0 = struct type t = A96 | B96 end
module M96_1 = struct type t = B96 of int | A96 end
let () = M96_0.(go [A96; B96] (function A96 -> 0 | B96 -> 1) [A96, A96; A96, B96; B96, A96; B96, B96])
let () = M96_1.(go [B96 5; A96] (function B96 n -> n + 0 | A96 -> 1) [B96 1, B96 2; B96 1, A96; A96, B96 2; A96, A96])
let () = print_newline ()

module M97_0 = struct type t = A97 | B97 end
module M97_1 = struct type t = B97 of int | A97 of int end
let () = M97_0.(go [A97; B97] (function A97 -> 0 | B97 -> 1) [A97, A97; A97, B97; B97, A97; B97, B97])
let () = M97_1.(go [B97 5; A97 5] (function B97 n -> n + 0 | A97 n -> n + 1) [B97 1, B97 2; B97 1, A97 2; A97 1, B97 2; A97 1, A97 2])
let () = print_newline ()

module M98_0 = struct type t = A98 | B98 end
module M98_1 = struct type t = B98 | C98 end
let () = M98_0.(go [A98; B98] (function A98 -> 0 | B98 -> 1) [A98, A98; A98, B98; B98, A98; B98, B98])
let () = M98_1.(go [B98; C98] (function B98 -> 0 | C98 -> 1) [B98, B98; B98, C98; C98, B98; C98, C98])
let () = print_newline ()

module M99_0 = struct type t = A99 | B99 end
module M99_1 = struct type t = B99 | C99 of int end
let () = M99_0.(go [A99; B99] (function A99 -> 0 | B99 -> 1) [A99, A99; A99, B99; B99, A99; B99, B99])
let () = M99_1.(go [B99; C99 5] (function B99 -> 0 | C99 n -> n + 1) [B99, B99; B99, C99 2; C99 1, B99; C99 1, C99 2])
let () = print_newline ()

module M100_0 = struct type t = A100 | B100 end
module M100_1 = struct type t = B100 of int | C100 end
let () = M100_0.(go [A100; B100] (function A100 -> 0 | B100 -> 1) [A100, A100; A100, B100; B100, A100; B100, B100])
let () = M100_1.(go [B100 5; C100] (function B100 n -> n + 0 | C100 -> 1) [B100 1, B100 2; B100 1, C100; C100, B100 2; C100, C100])
let () = print_newline ()

module M101_0 = struct type t = A101 | B101 end
module M101_1 = struct type t = B101 of int | C101 of int end
let () = M101_0.(go [A101; B101] (function A101 -> 0 | B101 -> 1) [A101, A101; A101, B101; B101, A101; B101, B101])
let () = M101_1.(go [B101 5; C101 5] (function B101 n -> n + 0 | C101 n -> n + 1) [B101 1, B101 2; B101 1, C101 2; C101 1, B101 2; C101 1, C101 2])
let () = print_newline ()

module M102_0 = struct type t = A102 | B102 end
module M102_1 = struct type t = C102 | A102 end
let () = M102_0.(go [A102; B102] (function A102 -> 0 | B102 -> 1) [A102, A102; A102, B102; B102, A102; B102, B102])
let () = M102_1.(go [C102; A102] (function C102 -> 0 | A102 -> 1) [C102, C102; C102, A102; A102, C102; A102, A102])
let () = print_newline ()

module M103_0 = struct type t = A103 | B103 end
module M103_1 = struct type t = C103 | A103 of int end
let () = M103_0.(go [A103; B103] (function A103 -> 0 | B103 -> 1) [A103, A103; A103, B103; B103, A103; B103, B103])
let () = M103_1.(go [C103; A103 5] (function C103 -> 0 | A103 n -> n + 1) [C103, C103; C103, A103 2; A103 1, C103; A103 1, A103 2])
let () = print_newline ()

module M104_0 = struct type t = A104 | B104 end
module M104_1 = struct type t = C104 of int | A104 end
let () = M104_0.(go [A104; B104] (function A104 -> 0 | B104 -> 1) [A104, A104; A104, B104; B104, A104; B104, B104])
let () = M104_1.(go [C104 5; A104] (function C104 n -> n + 0 | A104 -> 1) [C104 1, C104 2; C104 1, A104; A104, C104 2; A104, A104])
let () = print_newline ()

module M105_0 = struct type t = A105 | B105 end
module M105_1 = struct type t = C105 of int | A105 of int end
let () = M105_0.(go [A105; B105] (function A105 -> 0 | B105 -> 1) [A105, A105; A105, B105; B105, A105; B105, B105])
let () = M105_1.(go [C105 5; A105 5] (function C105 n -> n + 0 | A105 n -> n + 1) [C105 1, C105 2; C105 1, A105 2; A105 1, C105 2; A105 1, A105 2])
let () = print_newline ()

module M106_0 = struct type t = A106 | B106 end
module M106_1 = struct type t = C106 | B106 end
let () = M106_0.(go [A106; B106] (function A106 -> 0 | B106 -> 1) [A106, A106; A106, B106; B106, A106; B106, B106])
let () = M106_1.(go [C106; B106] (function C106 -> 0 | B106 -> 1) [C106, C106; C106, B106; B106, C106; B106, B106])
let () = print_newline ()

module M107_0 = struct type t = A107 | B107 end
module M107_1 = struct type t = C107 | B107 of int end
let () = M107_0.(go [A107; B107] (function A107 -> 0 | B107 -> 1) [A107, A107; A107, B107; B107, A107; B107, B107])
let () = M107_1.(go [C107; B107 5] (function C107 -> 0 | B107 n -> n + 1) [C107, C107; C107, B107 2; B107 1, C107; B107 1, B107 2])
let () = print_newline ()

module M108_0 = struct type t = A108 | B108 end
module M108_1 = struct type t = C108 of int | B108 end
let () = M108_0.(go [A108; B108] (function A108 -> 0 | B108 -> 1) [A108, A108; A108, B108; B108, A108; B108, B108])
let () = M108_1.(go [C108 5; B108] (function C108 n -> n + 0 | B108 -> 1) [C108 1, C108 2; C108 1, B108; B108, C108 2; B108, B108])
let () = print_newline ()

module M109_0 = struct type t = A109 | B109 end
module M109_1 = struct type t = C109 of int | B109 of int end
let () = M109_0.(go [A109; B109] (function A109 -> 0 | B109 -> 1) [A109, A109; A109, B109; B109, A109; B109, B109])
let () = M109_1.(go [C109 5; B109 5] (function C109 n -> n + 0 | B109 n -> n + 1) [C109 1, C109 2; C109 1, B109 2; B109 1, C109 2; B109 1, B109 2])
let () = print_newline ()

module M110_0 = struct type t = A110 | B110 end
module M110_1 = struct type t = A110 | B110 | C110 end
let () = M110_0.(go [A110; B110] (function A110 -> 0 | B110 -> 1) [A110, A110; A110, B110; B110, A110; B110, B110])
let () = M110_1.(go [A110; B110; C110] (function A110 -> 0 | B110 -> 1 | C110 -> 2) [A110, A110; A110, B110; A110, C110; B110, A110; B110, B110; B110, C110; C110, A110; C110, B110; C110, C110])
let () = print_newline ()

module M111_0 = struct type t = A111 | B111 end
module M111_1 = struct type t = A111 | B111 | C111 of int end
let () = M111_0.(go [A111; B111] (function A111 -> 0 | B111 -> 1) [A111, A111; A111, B111; B111, A111; B111, B111])
let () = M111_1.(go [A111; B111; C111 5] (function A111 -> 0 | B111 -> 1 | C111 n -> n + 2) [A111, A111; A111, B111; A111, C111 2; B111, A111; B111, B111; B111, C111 2; C111 1, A111; C111 1, B111; C111 1, C111 2])
let () = print_newline ()

module M112_0 = struct type t = A112 | B112 end
module M112_1 = struct type t = A112 | B112 of int | C112 end
let () = M112_0.(go [A112; B112] (function A112 -> 0 | B112 -> 1) [A112, A112; A112, B112; B112, A112; B112, B112])
let () = M112_1.(go [A112; B112 5; C112] (function A112 -> 0 | B112 n -> n + 1 | C112 -> 2) [A112, A112; A112, B112 2; A112, C112; B112 1, A112; B112 1, B112 2; B112 1, C112; C112, A112; C112, B112 2; C112, C112])
let () = print_newline ()

module M113_0 = struct type t = A113 | B113 end
module M113_1 = struct type t = A113 | B113 of int | C113 of int end
let () = M113_0.(go [A113; B113] (function A113 -> 0 | B113 -> 1) [A113, A113; A113, B113; B113, A113; B113, B113])
let () = M113_1.(go [A113; B113 5; C113 5] (function A113 -> 0 | B113 n -> n + 1 | C113 n -> n + 2) [A113, A113; A113, B113 2; A113, C113 2; B113 1, A113; B113 1, B113 2; B113 1, C113 2; C113 1, A113; C113 1, B113 2; C113 1, C113 2])
let () = print_newline ()

module M114_0 = struct type t = A114 | B114 end
module M114_1 = struct type t = A114 of int | B114 | C114 end
let () = M114_0.(go [A114; B114] (function A114 -> 0 | B114 -> 1) [A114, A114; A114, B114; B114, A114; B114, B114])
let () = M114_1.(go [A114 5; B114; C114] (function A114 n -> n + 0 | B114 -> 1 | C114 -> 2) [A114 1, A114 2; A114 1, B114; A114 1, C114; B114, A114 2; B114, B114; B114, C114; C114, A114 2; C114, B114; C114, C114])
let () = print_newline ()

module M115_0 = struct type t = A115 | B115 end
module M115_1 = struct type t = A115 of int | B115 | C115 of int end
let () = M115_0.(go [A115; B115] (function A115 -> 0 | B115 -> 1) [A115, A115; A115, B115; B115, A115; B115, B115])
let () = M115_1.(go [A115 5; B115; C115 5] (function A115 n -> n + 0 | B115 -> 1 | C115 n -> n + 2) [A115 1, A115 2; A115 1, B115; A115 1, C115 2; B115, A115 2; B115, B115; B115, C115 2; C115 1, A115 2; C115 1, B115; C115 1, C115 2])
let () = print_newline ()

module M116_0 = struct type t = A116 | B116 end
module M116_1 = struct type t = A116 of int | B116 of int | C116 end
let () = M116_0.(go [A116; B116] (function A116 -> 0 | B116 -> 1) [A116, A116; A116, B116; B116, A116; B116, B116])
let () = M116_1.(go [A116 5; B116 5; C116] (function A116 n -> n + 0 | B116 n -> n + 1 | C116 -> 2) [A116 1, A116 2; A116 1, B116 2; A116 1, C116; B116 1, A116 2; B116 1, B116 2; B116 1, C116; C116, A116 2; C116, B116 2; C116, C116])
let () = print_newline ()

module M117_0 = struct type t = A117 | B117 end
module M117_1 = struct type t = A117 of int | B117 of int | C117 of int end
let () = M117_0.(go [A117; B117] (function A117 -> 0 | B117 -> 1) [A117, A117; A117, B117; B117, A117; B117, B117])
let () = M117_1.(go [A117 5; B117 5; C117 5] (function A117 n -> n + 0 | B117 n -> n + 1 | C117 n -> n + 2) [A117 1, A117 2; A117 1, B117 2; A117 1, C117 2; B117 1, A117 2; B117 1, B117 2; B117 1, C117 2; C117 1, A117 2; C117 1, B117 2; C117 1, C117 2])
let () = print_newline ()

module M118_0 = struct type t = A118 | B118 end
module M118_1 = struct type t = A118 | C118 | B118 end
let () = M118_0.(go [A118; B118] (function A118 -> 0 | B118 -> 1) [A118, A118; A118, B118; B118, A118; B118, B118])
let () = M118_1.(go [A118; C118; B118] (function A118 -> 0 | C118 -> 1 | B118 -> 2) [A118, A118; A118, C118; A118, B118; C118, A118; C118, C118; C118, B118; B118, A118; B118, C118; B118, B118])
let () = print_newline ()

module M119_0 = struct type t = A119 | B119 end
module M119_1 = struct type t = A119 | C119 | B119 of int end
let () = M119_0.(go [A119; B119] (function A119 -> 0 | B119 -> 1) [A119, A119; A119, B119; B119, A119; B119, B119])
let () = M119_1.(go [A119; C119; B119 5] (function A119 -> 0 | C119 -> 1 | B119 n -> n + 2) [A119, A119; A119, C119; A119, B119 2; C119, A119; C119, C119; C119, B119 2; B119 1, A119; B119 1, C119; B119 1, B119 2])
let () = print_newline ()

module M120_0 = struct type t = A120 | B120 end
module M120_1 = struct type t = A120 | C120 of int | B120 end
let () = M120_0.(go [A120; B120] (function A120 -> 0 | B120 -> 1) [A120, A120; A120, B120; B120, A120; B120, B120])
let () = M120_1.(go [A120; C120 5; B120] (function A120 -> 0 | C120 n -> n + 1 | B120 -> 2) [A120, A120; A120, C120 2; A120, B120; C120 1, A120; C120 1, C120 2; C120 1, B120; B120, A120; B120, C120 2; B120, B120])
let () = print_newline ()

module M121_0 = struct type t = A121 | B121 end
module M121_1 = struct type t = A121 | C121 of int | B121 of int end
let () = M121_0.(go [A121; B121] (function A121 -> 0 | B121 -> 1) [A121, A121; A121, B121; B121, A121; B121, B121])
let () = M121_1.(go [A121; C121 5; B121 5] (function A121 -> 0 | C121 n -> n + 1 | B121 n -> n + 2) [A121, A121; A121, C121 2; A121, B121 2; C121 1, A121; C121 1, C121 2; C121 1, B121 2; B121 1, A121; B121 1, C121 2; B121 1, B121 2])
let () = print_newline ()

module M122_0 = struct type t = A122 | B122 end
module M122_1 = struct type t = A122 of int | C122 | B122 end
let () = M122_0.(go [A122; B122] (function A122 -> 0 | B122 -> 1) [A122, A122; A122, B122; B122, A122; B122, B122])
let () = M122_1.(go [A122 5; C122; B122] (function A122 n -> n + 0 | C122 -> 1 | B122 -> 2) [A122 1, A122 2; A122 1, C122; A122 1, B122; C122, A122 2; C122, C122; C122, B122; B122, A122 2; B122, C122; B122, B122])
let () = print_newline ()

module M123_0 = struct type t = A123 | B123 end
module M123_1 = struct type t = A123 of int | C123 | B123 of int end
let () = M123_0.(go [A123; B123] (function A123 -> 0 | B123 -> 1) [A123, A123; A123, B123; B123, A123; B123, B123])
let () = M123_1.(go [A123 5; C123; B123 5] (function A123 n -> n + 0 | C123 -> 1 | B123 n -> n + 2) [A123 1, A123 2; A123 1, C123; A123 1, B123 2; C123, A123 2; C123, C123; C123, B123 2; B123 1, A123 2; B123 1, C123; B123 1, B123 2])
let () = print_newline ()

module M124_0 = struct type t = A124 | B124 end
module M124_1 = struct type t = A124 of int | C124 of int | B124 end
let () = M124_0.(go [A124; B124] (function A124 -> 0 | B124 -> 1) [A124, A124; A124, B124; B124, A124; B124, B124])
let () = M124_1.(go [A124 5; C124 5; B124] (function A124 n -> n + 0 | C124 n -> n + 1 | B124 -> 2) [A124 1, A124 2; A124 1, C124 2; A124 1, B124; C124 1, A124 2; C124 1, C124 2; C124 1, B124; B124, A124 2; B124, C124 2; B124, B124])
let () = print_newline ()

module M125_0 = struct type t = A125 | B125 end
module M125_1 = struct type t = A125 of int | C125 of int | B125 of int end
let () = M125_0.(go [A125; B125] (function A125 -> 0 | B125 -> 1) [A125, A125; A125, B125; B125, A125; B125, B125])
let () = M125_1.(go [A125 5; C125 5; B125 5] (function A125 n -> n + 0 | C125 n -> n + 1 | B125 n -> n + 2) [A125 1, A125 2; A125 1, C125 2; A125 1, B125 2; C125 1, A125 2; C125 1, C125 2; C125 1, B125 2; B125 1, A125 2; B125 1, C125 2; B125 1, B125 2])
let () = print_newline ()

module M126_0 = struct type t = A126 | B126 end
module M126_1 = struct type t = B126 | A126 | C126 end
let () = M126_0.(go [A126; B126] (function A126 -> 0 | B126 -> 1) [A126, A126; B126, B126])
let () = M126_1.(go [B126; A126; C126] (function B126 -> 0 | A126 -> 1 | C126 -> 2) [B126, B126; B126, C126; A126, A126; A126, C126; C126, B126; C126, A126; C126, C126])
let () = print_newline ()

module M127_0 = struct type t = A127 | B127 end
module M127_1 = struct type t = B127 | A127 | C127 of int end
let () = M127_0.(go [A127; B127] (function A127 -> 0 | B127 -> 1) [A127, A127; B127, B127])
let () = M127_1.(go [B127; A127; C127 5] (function B127 -> 0 | A127 -> 1 | C127 n -> n + 2) [B127, B127; B127, C127 2; A127, A127; A127, C127 2; C127 1, B127; C127 1, A127; C127 1, C127 2])
let () = print_newline ()

module M128_0 = struct type t = A128 | B128 end
module M128_1 = struct type t = B128 | A128 of int | C128 end
let () = M128_0.(go [A128; B128] (function A128 -> 0 | B128 -> 1) [A128, A128; A128, B128; B128, A128; B128, B128])
let () = M128_1.(go [B128; A128 5; C128] (function B128 -> 0 | A128 n -> n + 1 | C128 -> 2) [B128, B128; B128, A128 2; B128, C128; A128 1, B128; A128 1, A128 2; A128 1, C128; C128, B128; C128, A128 2; C128, C128])
let () = print_newline ()

module M129_0 = struct type t = A129 | B129 end
module M129_1 = struct type t = B129 | A129 of int | C129 of int end
let () = M129_0.(go [A129; B129] (function A129 -> 0 | B129 -> 1) [A129, A129; A129, B129; B129, A129; B129, B129])
let () = M129_1.(go [B129; A129 5; C129 5] (function B129 -> 0 | A129 n -> n + 1 | C129 n -> n + 2) [B129, B129; B129, A129 2; B129, C129 2; A129 1, B129; A129 1, A129 2; A129 1, C129 2; C129 1, B129; C129 1, A129 2; C129 1, C129 2])
let () = print_newline ()

module M130_0 = struct type t = A130 | B130 end
module M130_1 = struct type t = B130 of int | A130 | C130 end
let () = M130_0.(go [A130; B130] (function A130 -> 0 | B130 -> 1) [A130, A130; A130, B130; B130, A130; B130, B130])
let () = M130_1.(go [B130 5; A130; C130] (function B130 n -> n + 0 | A130 -> 1 | C130 -> 2) [B130 1, B130 2; B130 1, A130; B130 1, C130; A130, B130 2; A130, A130; A130, C130; C130, B130 2; C130, A130; C130, C130])
let () = print_newline ()

module M131_0 = struct type t = A131 | B131 end
module M131_1 = struct type t = B131 of int | A131 | C131 of int end
let () = M131_0.(go [A131; B131] (function A131 -> 0 | B131 -> 1) [A131, A131; A131, B131; B131, A131; B131, B131])
let () = M131_1.(go [B131 5; A131; C131 5] (function B131 n -> n + 0 | A131 -> 1 | C131 n -> n + 2) [B131 1, B131 2; B131 1, A131; B131 1, C131 2; A131, B131 2; A131, A131; A131, C131 2; C131 1, B131 2; C131 1, A131; C131 1, C131 2])
let () = print_newline ()

module M132_0 = struct type t = A132 | B132 end
module M132_1 = struct type t = B132 of int | A132 of int | C132 end
let () = M132_0.(go [A132; B132] (function A132 -> 0 | B132 -> 1) [A132, A132; A132, B132; B132, A132; B132, B132])
let () = M132_1.(go [B132 5; A132 5; C132] (function B132 n -> n + 0 | A132 n -> n + 1 | C132 -> 2) [B132 1, B132 2; B132 1, A132 2; B132 1, C132; A132 1, B132 2; A132 1, A132 2; A132 1, C132; C132, B132 2; C132, A132 2; C132, C132])
let () = print_newline ()

module M133_0 = struct type t = A133 | B133 end
module M133_1 = struct type t = B133 of int | A133 of int | C133 of int end
let () = M133_0.(go [A133; B133] (function A133 -> 0 | B133 -> 1) [A133, A133; A133, B133; B133, A133; B133, B133])
let () = M133_1.(go [B133 5; A133 5; C133 5] (function B133 n -> n + 0 | A133 n -> n + 1 | C133 n -> n + 2) [B133 1, B133 2; B133 1, A133 2; B133 1, C133 2; A133 1, B133 2; A133 1, A133 2; A133 1, C133 2; C133 1, B133 2; C133 1, A133 2; C133 1, C133 2])
let () = print_newline ()

module M134_0 = struct type t = A134 | B134 end
module M134_1 = struct type t = B134 | C134 | A134 end
let () = M134_0.(go [A134; B134] (function A134 -> 0 | B134 -> 1) [A134, A134; B134, B134])
let () = M134_1.(go [B134; C134; A134] (function B134 -> 0 | C134 -> 1 | A134 -> 2) [B134, B134; B134, C134; C134, B134; C134, C134; C134, A134; A134, C134; A134, A134])
let () = print_newline ()

module M135_0 = struct type t = A135 | B135 end
module M135_1 = struct type t = B135 | C135 | A135 of int end
let () = M135_0.(go [A135; B135] (function A135 -> 0 | B135 -> 1) [A135, A135; A135, B135; B135, A135; B135, B135])
let () = M135_1.(go [B135; C135; A135 5] (function B135 -> 0 | C135 -> 1 | A135 n -> n + 2) [B135, B135; B135, C135; B135, A135 2; C135, B135; C135, C135; C135, A135 2; A135 1, B135; A135 1, C135; A135 1, A135 2])
let () = print_newline ()

module M136_0 = struct type t = A136 | B136 end
module M136_1 = struct type t = B136 | C136 of int | A136 end
let () = M136_0.(go [A136; B136] (function A136 -> 0 | B136 -> 1) [A136, A136; B136, B136])
let () = M136_1.(go [B136; C136 5; A136] (function B136 -> 0 | C136 n -> n + 1 | A136 -> 2) [B136, B136; B136, C136 2; C136 1, B136; C136 1, C136 2; C136 1, A136; A136, C136 2; A136, A136])
let () = print_newline ()

module M137_0 = struct type t = A137 | B137 end
module M137_1 = struct type t = B137 | C137 of int | A137 of int end
let () = M137_0.(go [A137; B137] (function A137 -> 0 | B137 -> 1) [A137, A137; A137, B137; B137, A137; B137, B137])
let () = M137_1.(go [B137; C137 5; A137 5] (function B137 -> 0 | C137 n -> n + 1 | A137 n -> n + 2) [B137, B137; B137, C137 2; B137, A137 2; C137 1, B137; C137 1, C137 2; C137 1, A137 2; A137 1, B137; A137 1, C137 2; A137 1, A137 2])
let () = print_newline ()

module M138_0 = struct type t = A138 | B138 end
module M138_1 = struct type t = B138 of int | C138 | A138 end
let () = M138_0.(go [A138; B138] (function A138 -> 0 | B138 -> 1) [A138, A138; A138, B138; B138, A138; B138, B138])
let () = M138_1.(go [B138 5; C138; A138] (function B138 n -> n + 0 | C138 -> 1 | A138 -> 2) [B138 1, B138 2; B138 1, C138; B138 1, A138; C138, B138 2; C138, C138; C138, A138; A138, B138 2; A138, C138; A138, A138])
let () = print_newline ()

module M139_0 = struct type t = A139 | B139 end
module M139_1 = struct type t = B139 of int | C139 | A139 of int end
let () = M139_0.(go [A139; B139] (function A139 -> 0 | B139 -> 1) [A139, A139; A139, B139; B139, A139; B139, B139])
let () = M139_1.(go [B139 5; C139; A139 5] (function B139 n -> n + 0 | C139 -> 1 | A139 n -> n + 2) [B139 1, B139 2; B139 1, C139; B139 1, A139 2; C139, B139 2; C139, C139; C139, A139 2; A139 1, B139 2; A139 1, C139; A139 1, A139 2])
let () = print_newline ()

module M140_0 = struct type t = A140 | B140 end
module M140_1 = struct type t = B140 of int | C140 of int | A140 end
let () = M140_0.(go [A140; B140] (function A140 -> 0 | B140 -> 1) [A140, A140; A140, B140; B140, A140; B140, B140])
let () = M140_1.(go [B140 5; C140 5; A140] (function B140 n -> n + 0 | C140 n -> n + 1 | A140 -> 2) [B140 1, B140 2; B140 1, C140 2; B140 1, A140; C140 1, B140 2; C140 1, C140 2; C140 1, A140; A140, B140 2; A140, C140 2; A140, A140])
let () = print_newline ()

module M141_0 = struct type t = A141 | B141 end
module M141_1 = struct type t = B141 of int | C141 of int | A141 of int end
let () = M141_0.(go [A141; B141] (function A141 -> 0 | B141 -> 1) [A141, A141; A141, B141; B141, A141; B141, B141])
let () = M141_1.(go [B141 5; C141 5; A141 5] (function B141 n -> n + 0 | C141 n -> n + 1 | A141 n -> n + 2) [B141 1, B141 2; B141 1, C141 2; B141 1, A141 2; C141 1, B141 2; C141 1, C141 2; C141 1, A141 2; A141 1, B141 2; A141 1, C141 2; A141 1, A141 2])
let () = print_newline ()

module M142_0 = struct type t = A142 | B142 end
module M142_1 = struct type t = C142 | A142 | B142 end
let () = M142_0.(go [A142; B142] (function A142 -> 0 | B142 -> 1) [A142, A142; A142, B142; B142, A142; B142, B142])
let () = M142_1.(go [C142; A142; B142] (function C142 -> 0 | A142 -> 1 | B142 -> 2) [C142, C142; C142, A142; C142, B142; A142, C142; A142, A142; A142, B142; B142, C142; B142, A142; B142, B142])
let () = print_newline ()

module M143_0 = struct type t = A143 | B143 end
module M143_1 = struct type t = C143 | A143 | B143 of int end
let () = M143_0.(go [A143; B143] (function A143 -> 0 | B143 -> 1) [A143, A143; A143, B143; B143, A143; B143, B143])
let () = M143_1.(go [C143; A143; B143 5] (function C143 -> 0 | A143 -> 1 | B143 n -> n + 2) [C143, C143; C143, A143; C143, B143 2; A143, C143; A143, A143; A143, B143 2; B143 1, C143; B143 1, A143; B143 1, B143 2])
let () = print_newline ()

module M144_0 = struct type t = A144 | B144 end
module M144_1 = struct type t = C144 | A144 of int | B144 end
let () = M144_0.(go [A144; B144] (function A144 -> 0 | B144 -> 1) [A144, A144; A144, B144; B144, A144; B144, B144])
let () = M144_1.(go [C144; A144 5; B144] (function C144 -> 0 | A144 n -> n + 1 | B144 -> 2) [C144, C144; C144, A144 2; C144, B144; A144 1, C144; A144 1, A144 2; A144 1, B144; B144, C144; B144, A144 2; B144, B144])
let () = print_newline ()

module M145_0 = struct type t = A145 | B145 end
module M145_1 = struct type t = C145 | A145 of int | B145 of int end
let () = M145_0.(go [A145; B145] (function A145 -> 0 | B145 -> 1) [A145, A145; A145, B145; B145, A145; B145, B145])
let () = M145_1.(go [C145; A145 5; B145 5] (function C145 -> 0 | A145 n -> n + 1 | B145 n -> n + 2) [C145, C145; C145, A145 2; C145, B145 2; A145 1, C145; A145 1, A145 2; A145 1, B145 2; B145 1, C145; B145 1, A145 2; B145 1, B145 2])
let () = print_newline ()

module M146_0 = struct type t = A146 | B146 end
module M146_1 = struct type t = C146 of int | A146 | B146 end
let () = M146_0.(go [A146; B146] (function A146 -> 0 | B146 -> 1) [A146, A146; A146, B146; B146, A146; B146, B146])
let () = M146_1.(go [C146 5; A146; B146] (function C146 n -> n + 0 | A146 -> 1 | B146 -> 2) [C146 1, C146 2; C146 1, A146; C146 1, B146; A146, C146 2; A146, A146; A146, B146; B146, C146 2; B146, A146; B146, B146])
let () = print_newline ()

module M147_0 = struct type t = A147 | B147 end
module M147_1 = struct type t = C147 of int | A147 | B147 of int end
let () = M147_0.(go [A147; B147] (function A147 -> 0 | B147 -> 1) [A147, A147; A147, B147; B147, A147; B147, B147])
let () = M147_1.(go [C147 5; A147; B147 5] (function C147 n -> n + 0 | A147 -> 1 | B147 n -> n + 2) [C147 1, C147 2; C147 1, A147; C147 1, B147 2; A147, C147 2; A147, A147; A147, B147 2; B147 1, C147 2; B147 1, A147; B147 1, B147 2])
let () = print_newline ()

module M148_0 = struct type t = A148 | B148 end
module M148_1 = struct type t = C148 of int | A148 of int | B148 end
let () = M148_0.(go [A148; B148] (function A148 -> 0 | B148 -> 1) [A148, A148; A148, B148; B148, A148; B148, B148])
let () = M148_1.(go [C148 5; A148 5; B148] (function C148 n -> n + 0 | A148 n -> n + 1 | B148 -> 2) [C148 1, C148 2; C148 1, A148 2; C148 1, B148; A148 1, C148 2; A148 1, A148 2; A148 1, B148; B148, C148 2; B148, A148 2; B148, B148])
let () = print_newline ()

module M149_0 = struct type t = A149 | B149 end
module M149_1 = struct type t = C149 of int | A149 of int | B149 of int end
let () = M149_0.(go [A149; B149] (function A149 -> 0 | B149 -> 1) [A149, A149; A149, B149; B149, A149; B149, B149])
let () = M149_1.(go [C149 5; A149 5; B149 5] (function C149 n -> n + 0 | A149 n -> n + 1 | B149 n -> n + 2) [C149 1, C149 2; C149 1, A149 2; C149 1, B149 2; A149 1, C149 2; A149 1, A149 2; A149 1, B149 2; B149 1, C149 2; B149 1, A149 2; B149 1, B149 2])
let () = print_newline ()

module M150_0 = struct type t = A150 | B150 end
module M150_1 = struct type t = C150 | B150 | A150 end
let () = M150_0.(go [A150; B150] (function A150 -> 0 | B150 -> 1) [A150, A150; B150, B150])
let () = M150_1.(go [C150; B150; A150] (function C150 -> 0 | B150 -> 1 | A150 -> 2) [C150, C150; C150, B150; C150, A150; B150, C150; B150, B150; A150, C150; A150, A150])
let () = print_newline ()

module M151_0 = struct type t = A151 | B151 end
module M151_1 = struct type t = C151 | B151 | A151 of int end
let () = M151_0.(go [A151; B151] (function A151 -> 0 | B151 -> 1) [A151, A151; A151, B151; B151, A151; B151, B151])
let () = M151_1.(go [C151; B151; A151 5] (function C151 -> 0 | B151 -> 1 | A151 n -> n + 2) [C151, C151; C151, B151; C151, A151 2; B151, C151; B151, B151; B151, A151 2; A151 1, C151; A151 1, B151; A151 1, A151 2])
let () = print_newline ()

module M152_0 = struct type t = A152 | B152 end
module M152_1 = struct type t = C152 | B152 of int | A152 end
let () = M152_0.(go [A152; B152] (function A152 -> 0 | B152 -> 1) [A152, A152; A152, B152; B152, A152; B152, B152])
let () = M152_1.(go [C152; B152 5; A152] (function C152 -> 0 | B152 n -> n + 1 | A152 -> 2) [C152, C152; C152, B152 2; C152, A152; B152 1, C152; B152 1, B152 2; B152 1, A152; A152, C152; A152, B152 2; A152, A152])
let () = print_newline ()

module M153_0 = struct type t = A153 | B153 end
module M153_1 = struct type t = C153 | B153 of int | A153 of int end
let () = M153_0.(go [A153; B153] (function A153 -> 0 | B153 -> 1) [A153, A153; A153, B153; B153, A153; B153, B153])
let () = M153_1.(go [C153; B153 5; A153 5] (function C153 -> 0 | B153 n -> n + 1 | A153 n -> n + 2) [C153, C153; C153, B153 2; C153, A153 2; B153 1, C153; B153 1, B153 2; B153 1, A153 2; A153 1, C153; A153 1, B153 2; A153 1, A153 2])
let () = print_newline ()

module M154_0 = struct type t = A154 | B154 end
module M154_1 = struct type t = C154 of int | B154 | A154 end
let () = M154_0.(go [A154; B154] (function A154 -> 0 | B154 -> 1) [A154, A154; B154, B154])
let () = M154_1.(go [C154 5; B154; A154] (function C154 n -> n + 0 | B154 -> 1 | A154 -> 2) [C154 1, C154 2; C154 1, B154; C154 1, A154; B154, C154 2; B154, B154; A154, C154 2; A154, A154])
let () = print_newline ()

module M155_0 = struct type t = A155 | B155 end
module M155_1 = struct type t = C155 of int | B155 | A155 of int end
let () = M155_0.(go [A155; B155] (function A155 -> 0 | B155 -> 1) [A155, A155; A155, B155; B155, A155; B155, B155])
let () = M155_1.(go [C155 5; B155; A155 5] (function C155 n -> n + 0 | B155 -> 1 | A155 n -> n + 2) [C155 1, C155 2; C155 1, B155; C155 1, A155 2; B155, C155 2; B155, B155; B155, A155 2; A155 1, C155 2; A155 1, B155; A155 1, A155 2])
let () = print_newline ()

module M156_0 = struct type t = A156 | B156 end
module M156_1 = struct type t = C156 of int | B156 of int | A156 end
let () = M156_0.(go [A156; B156] (function A156 -> 0 | B156 -> 1) [A156, A156; A156, B156; B156, A156; B156, B156])
let () = M156_1.(go [C156 5; B156 5; A156] (function C156 n -> n + 0 | B156 n -> n + 1 | A156 -> 2) [C156 1, C156 2; C156 1, B156 2; C156 1, A156; B156 1, C156 2; B156 1, B156 2; B156 1, A156; A156, C156 2; A156, B156 2; A156, A156])
let () = print_newline ()

module M157_0 = struct type t = A157 | B157 end
module M157_1 = struct type t = C157 of int | B157 of int | A157 of int end
let () = M157_0.(go [A157; B157] (function A157 -> 0 | B157 -> 1) [A157, A157; A157, B157; B157, A157; B157, B157])
let () = M157_1.(go [C157 5; B157 5; A157 5] (function C157 n -> n + 0 | B157 n -> n + 1 | A157 n -> n + 2) [C157 1, C157 2; C157 1, B157 2; C157 1, A157 2; B157 1, C157 2; B157 1, B157 2; B157 1, A157 2; A157 1, C157 2; A157 1, B157 2; A157 1, A157 2])
let () = print_newline ()

module M158_0 = struct type t = A158 | B158 of int end
module M158_1 = struct type t = A158 end
let () = M158_0.(go [A158; B158 5] (function A158 -> 0 | B158 n -> n + 1) [A158, A158; A158, B158 2; B158 1, A158; B158 1, B158 2])
let () = M158_1.(go [A158] (function A158 -> 0) [A158, A158])
let () = print_newline ()

module M159_0 = struct type t = A159 | B159 of int end
module M159_1 = struct type t = A159 of int end
let () = M159_0.(go [A159; B159 5] (function A159 -> 0 | B159 n -> n + 1) [A159, A159; A159, B159 2; B159 1, A159; B159 1, B159 2])
let () = M159_1.(go [A159 5] (function A159 n -> n + 0) [A159 1, A159 2])
let () = print_newline ()

module M160_0 = struct type t = A160 | B160 of int end
module M160_1 = struct type t = B160 end
let () = M160_0.(go [A160; B160 5] (function A160 -> 0 | B160 n -> n + 1) [A160, A160; A160, B160 2; B160 1, A160; B160 1, B160 2])
let () = M160_1.(go [B160] (function B160 -> 0) [B160, B160])
let () = print_newline ()

module M161_0 = struct type t = A161 | B161 of int end
module M161_1 = struct type t = B161 of int end
let () = M161_0.(go [A161; B161 5] (function A161 -> 0 | B161 n -> n + 1) [A161, A161; A161, B161 2; B161 1, A161; B161 1, B161 2])
let () = M161_1.(go [B161 5] (function B161 n -> n + 0) [B161 1, B161 2])
let () = print_newline ()

module M162_0 = struct type t = A162 | B162 of int end
module M162_1 = struct type t = C162 end
let () = M162_0.(go [A162; B162 5] (function A162 -> 0 | B162 n -> n + 1) [A162, A162; A162, B162 2; B162 1, A162; B162 1, B162 2])
let () = M162_1.(go [C162] (function C162 -> 0) [C162, C162])
let () = print_newline ()

module M163_0 = struct type t = A163 | B163 of int end
module M163_1 = struct type t = C163 of int end
let () = M163_0.(go [A163; B163 5] (function A163 -> 0 | B163 n -> n + 1) [A163, A163; A163, B163 2; B163 1, A163; B163 1, B163 2])
let () = M163_1.(go [C163 5] (function C163 n -> n + 0) [C163 1, C163 2])
let () = print_newline ()

module M164_0 = struct type t = A164 | B164 of int end
module M164_1 = struct type t = A164 | B164 end
let () = M164_0.(go [A164; B164 5] (function A164 -> 0 | B164 n -> n + 1) [A164, A164; A164, B164 2; B164 1, A164; B164 1, B164 2])
let () = M164_1.(go [A164; B164] (function A164 -> 0 | B164 -> 1) [A164, A164; A164, B164; B164, A164; B164, B164])
let () = print_newline ()

module M165_0 = struct type t = A165 | B165 of int end
module M165_1 = struct type t = A165 | B165 of int end
let () = M165_0.(go [A165; B165 5] (function A165 -> 0 | B165 n -> n + 1) [A165, A165; A165, B165 2; B165 1, A165; B165 1, B165 2])
let () = M165_1.(go [A165; B165 5] (function A165 -> 0 | B165 n -> n + 1) [A165, A165; A165, B165 2; B165 1, A165; B165 1, B165 2])
let () = print_newline ()

module M166_0 = struct type t = A166 | B166 of int end
module M166_1 = struct type t = A166 of int | B166 end
let () = M166_0.(go [A166; B166 5] (function A166 -> 0 | B166 n -> n + 1) [A166, A166; A166, B166 2; B166 1, A166; B166 1, B166 2])
let () = M166_1.(go [A166 5; B166] (function A166 n -> n + 0 | B166 -> 1) [A166 1, A166 2; A166 1, B166; B166, A166 2; B166, B166])
let () = print_newline ()

module M167_0 = struct type t = A167 | B167 of int end
module M167_1 = struct type t = A167 of int | B167 of int end
let () = M167_0.(go [A167; B167 5] (function A167 -> 0 | B167 n -> n + 1) [A167, A167; A167, B167 2; B167 1, A167; B167 1, B167 2])
let () = M167_1.(go [A167 5; B167 5] (function A167 n -> n + 0 | B167 n -> n + 1) [A167 1, A167 2; A167 1, B167 2; B167 1, A167 2; B167 1, B167 2])
let () = print_newline ()

module M168_0 = struct type t = A168 | B168 of int end
module M168_1 = struct type t = A168 | C168 end
let () = M168_0.(go [A168; B168 5] (function A168 -> 0 | B168 n -> n + 1) [A168, A168; A168, B168 2; B168 1, A168; B168 1, B168 2])
let () = M168_1.(go [A168; C168] (function A168 -> 0 | C168 -> 1) [A168, A168; A168, C168; C168, A168; C168, C168])
let () = print_newline ()

module M169_0 = struct type t = A169 | B169 of int end
module M169_1 = struct type t = A169 | C169 of int end
let () = M169_0.(go [A169; B169 5] (function A169 -> 0 | B169 n -> n + 1) [A169, A169; A169, B169 2; B169 1, A169; B169 1, B169 2])
let () = M169_1.(go [A169; C169 5] (function A169 -> 0 | C169 n -> n + 1) [A169, A169; A169, C169 2; C169 1, A169; C169 1, C169 2])
let () = print_newline ()

module M170_0 = struct type t = A170 | B170 of int end
module M170_1 = struct type t = A170 of int | C170 end
let () = M170_0.(go [A170; B170 5] (function A170 -> 0 | B170 n -> n + 1) [A170, A170; A170, B170 2; B170 1, A170; B170 1, B170 2])
let () = M170_1.(go [A170 5; C170] (function A170 n -> n + 0 | C170 -> 1) [A170 1, A170 2; A170 1, C170; C170, A170 2; C170, C170])
let () = print_newline ()

module M171_0 = struct type t = A171 | B171 of int end
module M171_1 = struct type t = A171 of int | C171 of int end
let () = M171_0.(go [A171; B171 5] (function A171 -> 0 | B171 n -> n + 1) [A171, A171; A171, B171 2; B171 1, A171; B171 1, B171 2])
let () = M171_1.(go [A171 5; C171 5] (function A171 n -> n + 0 | C171 n -> n + 1) [A171 1, A171 2; A171 1, C171 2; C171 1, A171 2; C171 1, C171 2])
let () = print_newline ()

module M172_0 = struct type t = A172 | B172 of int end
module M172_1 = struct type t = B172 | A172 end
let () = M172_0.(go [A172; B172 5] (function A172 -> 0 | B172 n -> n + 1) [A172, A172; A172, B172 2; B172 1, A172; B172 1, B172 2])
let () = M172_1.(go [B172; A172] (function B172 -> 0 | A172 -> 1) [B172, B172; B172, A172; A172, B172; A172, A172])
let () = print_newline ()

module M173_0 = struct type t = A173 | B173 of int end
module M173_1 = struct type t = B173 | A173 of int end
let () = M173_0.(go [A173; B173 5] (function A173 -> 0 | B173 n -> n + 1) [A173, A173; A173, B173 2; B173 1, A173; B173 1, B173 2])
let () = M173_1.(go [B173; A173 5] (function B173 -> 0 | A173 n -> n + 1) [B173, B173; B173, A173 2; A173 1, B173; A173 1, A173 2])
let () = print_newline ()

module M174_0 = struct type t = A174 | B174 of int end
module M174_1 = struct type t = B174 of int | A174 end
let () = M174_0.(go [A174; B174 5] (function A174 -> 0 | B174 n -> n + 1) [A174, A174; A174, B174 2; B174 1, A174; B174 1, B174 2])
let () = M174_1.(go [B174 5; A174] (function B174 n -> n + 0 | A174 -> 1) [B174 1, B174 2; B174 1, A174; A174, B174 2; A174, A174])
let () = print_newline ()

module M175_0 = struct type t = A175 | B175 of int end
module M175_1 = struct type t = B175 of int | A175 of int end
let () = M175_0.(go [A175; B175 5] (function A175 -> 0 | B175 n -> n + 1) [A175, A175; A175, B175 2; B175 1, A175; B175 1, B175 2])
let () = M175_1.(go [B175 5; A175 5] (function B175 n -> n + 0 | A175 n -> n + 1) [B175 1, B175 2; B175 1, A175 2; A175 1, B175 2; A175 1, A175 2])
let () = print_newline ()

module M176_0 = struct type t = A176 | B176 of int end
module M176_1 = struct type t = B176 | C176 end
let () = M176_0.(go [A176; B176 5] (function A176 -> 0 | B176 n -> n + 1) [A176, A176; A176, B176 2; B176 1, A176; B176 1, B176 2])
let () = M176_1.(go [B176; C176] (function B176 -> 0 | C176 -> 1) [B176, B176; B176, C176; C176, B176; C176, C176])
let () = print_newline ()

module M177_0 = struct type t = A177 | B177 of int end
module M177_1 = struct type t = B177 | C177 of int end
let () = M177_0.(go [A177; B177 5] (function A177 -> 0 | B177 n -> n + 1) [A177, A177; A177, B177 2; B177 1, A177; B177 1, B177 2])
let () = M177_1.(go [B177; C177 5] (function B177 -> 0 | C177 n -> n + 1) [B177, B177; B177, C177 2; C177 1, B177; C177 1, C177 2])
let () = print_newline ()

module M178_0 = struct type t = A178 | B178 of int end
module M178_1 = struct type t = B178 of int | C178 end
let () = M178_0.(go [A178; B178 5] (function A178 -> 0 | B178 n -> n + 1) [A178, A178; A178, B178 2; B178 1, A178; B178 1, B178 2])
let () = M178_1.(go [B178 5; C178] (function B178 n -> n + 0 | C178 -> 1) [B178 1, B178 2; B178 1, C178; C178, B178 2; C178, C178])
let () = print_newline ()

module M179_0 = struct type t = A179 | B179 of int end
module M179_1 = struct type t = B179 of int | C179 of int end
let () = M179_0.(go [A179; B179 5] (function A179 -> 0 | B179 n -> n + 1) [A179, A179; A179, B179 2; B179 1, A179; B179 1, B179 2])
let () = M179_1.(go [B179 5; C179 5] (function B179 n -> n + 0 | C179 n -> n + 1) [B179 1, B179 2; B179 1, C179 2; C179 1, B179 2; C179 1, C179 2])
let () = print_newline ()

module M180_0 = struct type t = A180 | B180 of int end
module M180_1 = struct type t = C180 | A180 end
let () = M180_0.(go [A180; B180 5] (function A180 -> 0 | B180 n -> n + 1) [A180, A180; A180, B180 2; B180 1, A180; B180 1, B180 2])
let () = M180_1.(go [C180; A180] (function C180 -> 0 | A180 -> 1) [C180, C180; C180, A180; A180, C180; A180, A180])
let () = print_newline ()

module M181_0 = struct type t = A181 | B181 of int end
module M181_1 = struct type t = C181 | A181 of int end
let () = M181_0.(go [A181; B181 5] (function A181 -> 0 | B181 n -> n + 1) [A181, A181; A181, B181 2; B181 1, A181; B181 1, B181 2])
let () = M181_1.(go [C181; A181 5] (function C181 -> 0 | A181 n -> n + 1) [C181, C181; C181, A181 2; A181 1, C181; A181 1, A181 2])
let () = print_newline ()

module M182_0 = struct type t = A182 | B182 of int end
module M182_1 = struct type t = C182 of int | A182 end
let () = M182_0.(go [A182; B182 5] (function A182 -> 0 | B182 n -> n + 1) [A182, A182; A182, B182 2; B182 1, A182; B182 1, B182 2])
let () = M182_1.(go [C182 5; A182] (function C182 n -> n + 0 | A182 -> 1) [C182 1, C182 2; C182 1, A182; A182, C182 2; A182, A182])
let () = print_newline ()

module M183_0 = struct type t = A183 | B183 of int end
module M183_1 = struct type t = C183 of int | A183 of int end
let () = M183_0.(go [A183; B183 5] (function A183 -> 0 | B183 n -> n + 1) [A183, A183; A183, B183 2; B183 1, A183; B183 1, B183 2])
let () = M183_1.(go [C183 5; A183 5] (function C183 n -> n + 0 | A183 n -> n + 1) [C183 1, C183 2; C183 1, A183 2; A183 1, C183 2; A183 1, A183 2])
let () = print_newline ()

module M184_0 = struct type t = A184 | B184 of int end
module M184_1 = struct type t = C184 | B184 end
let () = M184_0.(go [A184; B184 5] (function A184 -> 0 | B184 n -> n + 1) [A184, A184; A184, B184 2; B184 1, A184; B184 1, B184 2])
let () = M184_1.(go [C184; B184] (function C184 -> 0 | B184 -> 1) [C184, C184; C184, B184; B184, C184; B184, B184])
let () = print_newline ()

module M185_0 = struct type t = A185 | B185 of int end
module M185_1 = struct type t = C185 | B185 of int end
let () = M185_0.(go [A185; B185 5] (function A185 -> 0 | B185 n -> n + 1) [A185, A185; A185, B185 2; B185 1, A185; B185 1, B185 2])
let () = M185_1.(go [C185; B185 5] (function C185 -> 0 | B185 n -> n + 1) [C185, C185; C185, B185 2; B185 1, C185; B185 1, B185 2])
let () = print_newline ()

module M186_0 = struct type t = A186 | B186 of int end
module M186_1 = struct type t = C186 of int | B186 end
let () = M186_0.(go [A186; B186 5] (function A186 -> 0 | B186 n -> n + 1) [A186, A186; A186, B186 2; B186 1, A186; B186 1, B186 2])
let () = M186_1.(go [C186 5; B186] (function C186 n -> n + 0 | B186 -> 1) [C186 1, C186 2; C186 1, B186; B186, C186 2; B186, B186])
let () = print_newline ()

module M187_0 = struct type t = A187 | B187 of int end
module M187_1 = struct type t = C187 of int | B187 of int end
let () = M187_0.(go [A187; B187 5] (function A187 -> 0 | B187 n -> n + 1) [A187, A187; A187, B187 2; B187 1, A187; B187 1, B187 2])
let () = M187_1.(go [C187 5; B187 5] (function C187 n -> n + 0 | B187 n -> n + 1) [C187 1, C187 2; C187 1, B187 2; B187 1, C187 2; B187 1, B187 2])
let () = print_newline ()

module M188_0 = struct type t = A188 | B188 of int end
module M188_1 = struct type t = A188 | B188 | C188 end
let () = M188_0.(go [A188; B188 5] (function A188 -> 0 | B188 n -> n + 1) [A188, A188; A188, B188 2; B188 1, A188; B188 1, B188 2])
let () = M188_1.(go [A188; B188; C188] (function A188 -> 0 | B188 -> 1 | C188 -> 2) [A188, A188; A188, B188; A188, C188; B188, A188; B188, B188; B188, C188; C188, A188; C188, B188; C188, C188])
let () = print_newline ()

module M189_0 = struct type t = A189 | B189 of int end
module M189_1 = struct type t = A189 | B189 | C189 of int end
let () = M189_0.(go [A189; B189 5] (function A189 -> 0 | B189 n -> n + 1) [A189, A189; A189, B189 2; B189 1, A189; B189 1, B189 2])
let () = M189_1.(go [A189; B189; C189 5] (function A189 -> 0 | B189 -> 1 | C189 n -> n + 2) [A189, A189; A189, B189; A189, C189 2; B189, A189; B189, B189; B189, C189 2; C189 1, A189; C189 1, B189; C189 1, C189 2])
let () = print_newline ()

module M190_0 = struct type t = A190 | B190 of int end
module M190_1 = struct type t = A190 | B190 of int | C190 end
let () = M190_0.(go [A190; B190 5] (function A190 -> 0 | B190 n -> n + 1) [A190, A190; A190, B190 2; B190 1, A190; B190 1, B190 2])
let () = M190_1.(go [A190; B190 5; C190] (function A190 -> 0 | B190 n -> n + 1 | C190 -> 2) [A190, A190; A190, B190 2; A190, C190; B190 1, A190; B190 1, B190 2; B190 1, C190; C190, A190; C190, B190 2; C190, C190])
let () = print_newline ()

module M191_0 = struct type t = A191 | B191 of int end
module M191_1 = struct type t = A191 | B191 of int | C191 of int end
let () = M191_0.(go [A191; B191 5] (function A191 -> 0 | B191 n -> n + 1) [A191, A191; A191, B191 2; B191 1, A191; B191 1, B191 2])
let () = M191_1.(go [A191; B191 5; C191 5] (function A191 -> 0 | B191 n -> n + 1 | C191 n -> n + 2) [A191, A191; A191, B191 2; A191, C191 2; B191 1, A191; B191 1, B191 2; B191 1, C191 2; C191 1, A191; C191 1, B191 2; C191 1, C191 2])
let () = print_newline ()

module M192_0 = struct type t = A192 | B192 of int end
module M192_1 = struct type t = A192 of int | B192 | C192 end
let () = M192_0.(go [A192; B192 5] (function A192 -> 0 | B192 n -> n + 1) [A192, A192; A192, B192 2; B192 1, A192; B192 1, B192 2])
let () = M192_1.(go [A192 5; B192; C192] (function A192 n -> n + 0 | B192 -> 1 | C192 -> 2) [A192 1, A192 2; A192 1, B192; A192 1, C192; B192, A192 2; B192, B192; B192, C192; C192, A192 2; C192, B192; C192, C192])
let () = print_newline ()

module M193_0 = struct type t = A193 | B193 of int end
module M193_1 = struct type t = A193 of int | B193 | C193 of int end
let () = M193_0.(go [A193; B193 5] (function A193 -> 0 | B193 n -> n + 1) [A193, A193; A193, B193 2; B193 1, A193; B193 1, B193 2])
let () = M193_1.(go [A193 5; B193; C193 5] (function A193 n -> n + 0 | B193 -> 1 | C193 n -> n + 2) [A193 1, A193 2; A193 1, B193; A193 1, C193 2; B193, A193 2; B193, B193; B193, C193 2; C193 1, A193 2; C193 1, B193; C193 1, C193 2])
let () = print_newline ()

module M194_0 = struct type t = A194 | B194 of int end
module M194_1 = struct type t = A194 of int | B194 of int | C194 end
let () = M194_0.(go [A194; B194 5] (function A194 -> 0 | B194 n -> n + 1) [A194, A194; A194, B194 2; B194 1, A194; B194 1, B194 2])
let () = M194_1.(go [A194 5; B194 5; C194] (function A194 n -> n + 0 | B194 n -> n + 1 | C194 -> 2) [A194 1, A194 2; A194 1, B194 2; A194 1, C194; B194 1, A194 2; B194 1, B194 2; B194 1, C194; C194, A194 2; C194, B194 2; C194, C194])
let () = print_newline ()

module M195_0 = struct type t = A195 | B195 of int end
module M195_1 = struct type t = A195 of int | B195 of int | C195 of int end
let () = M195_0.(go [A195; B195 5] (function A195 -> 0 | B195 n -> n + 1) [A195, A195; A195, B195 2; B195 1, A195; B195 1, B195 2])
let () = M195_1.(go [A195 5; B195 5; C195 5] (function A195 n -> n + 0 | B195 n -> n + 1 | C195 n -> n + 2) [A195 1, A195 2; A195 1, B195 2; A195 1, C195 2; B195 1, A195 2; B195 1, B195 2; B195 1, C195 2; C195 1, A195 2; C195 1, B195 2; C195 1, C195 2])
let () = print_newline ()

module M196_0 = struct type t = A196 | B196 of int end
module M196_1 = struct type t = A196 | C196 | B196 end
let () = M196_0.(go [A196; B196 5] (function A196 -> 0 | B196 n -> n + 1) [A196, A196; A196, B196 2; B196 1, A196; B196 1, B196 2])
let () = M196_1.(go [A196; C196; B196] (function A196 -> 0 | C196 -> 1 | B196 -> 2) [A196, A196; A196, C196; A196, B196; C196, A196; C196, C196; C196, B196; B196, A196; B196, C196; B196, B196])
let () = print_newline ()

module M197_0 = struct type t = A197 | B197 of int end
module M197_1 = struct type t = A197 | C197 | B197 of int end
let () = M197_0.(go [A197; B197 5] (function A197 -> 0 | B197 n -> n + 1) [A197, A197; A197, B197 2; B197 1, A197; B197 1, B197 2])
let () = M197_1.(go [A197; C197; B197 5] (function A197 -> 0 | C197 -> 1 | B197 n -> n + 2) [A197, A197; A197, C197; A197, B197 2; C197, A197; C197, C197; C197, B197 2; B197 1, A197; B197 1, C197; B197 1, B197 2])
let () = print_newline ()

module M198_0 = struct type t = A198 | B198 of int end
module M198_1 = struct type t = A198 | C198 of int | B198 end
let () = M198_0.(go [A198; B198 5] (function A198 -> 0 | B198 n -> n + 1) [A198, A198; A198, B198 2; B198 1, A198; B198 1, B198 2])
let () = M198_1.(go [A198; C198 5; B198] (function A198 -> 0 | C198 n -> n + 1 | B198 -> 2) [A198, A198; A198, C198 2; A198, B198; C198 1, A198; C198 1, C198 2; C198 1, B198; B198, A198; B198, C198 2; B198, B198])
let () = print_newline ()

module M199_0 = struct type t = A199 | B199 of int end
module M199_1 = struct type t = A199 | C199 of int | B199 of int end
let () = M199_0.(go [A199; B199 5] (function A199 -> 0 | B199 n -> n + 1) [A199, A199; A199, B199 2; B199 1, A199; B199 1, B199 2])
let () = M199_1.(go [A199; C199 5; B199 5] (function A199 -> 0 | C199 n -> n + 1 | B199 n -> n + 2) [A199, A199; A199, C199 2; A199, B199 2; C199 1, A199; C199 1, C199 2; C199 1, B199 2; B199 1, A199; B199 1, C199 2; B199 1, B199 2])
let () = print_newline ()

module M200_0 = struct type t = A200 | B200 of int end
module M200_1 = struct type t = A200 of int | C200 | B200 end
let () = M200_0.(go [A200; B200 5] (function A200 -> 0 | B200 n -> n + 1) [A200, A200; A200, B200 2; B200 1, A200; B200 1, B200 2])
let () = M200_1.(go [A200 5; C200; B200] (function A200 n -> n + 0 | C200 -> 1 | B200 -> 2) [A200 1, A200 2; A200 1, C200; A200 1, B200; C200, A200 2; C200, C200; C200, B200; B200, A200 2; B200, C200; B200, B200])
let () = print_newline ()

module M201_0 = struct type t = A201 | B201 of int end
module M201_1 = struct type t = A201 of int | C201 | B201 of int end
let () = M201_0.(go [A201; B201 5] (function A201 -> 0 | B201 n -> n + 1) [A201, A201; A201, B201 2; B201 1, A201; B201 1, B201 2])
let () = M201_1.(go [A201 5; C201; B201 5] (function A201 n -> n + 0 | C201 -> 1 | B201 n -> n + 2) [A201 1, A201 2; A201 1, C201; A201 1, B201 2; C201, A201 2; C201, C201; C201, B201 2; B201 1, A201 2; B201 1, C201; B201 1, B201 2])
let () = print_newline ()

module M202_0 = struct type t = A202 | B202 of int end
module M202_1 = struct type t = A202 of int | C202 of int | B202 end
let () = M202_0.(go [A202; B202 5] (function A202 -> 0 | B202 n -> n + 1) [A202, A202; A202, B202 2; B202 1, A202; B202 1, B202 2])
let () = M202_1.(go [A202 5; C202 5; B202] (function A202 n -> n + 0 | C202 n -> n + 1 | B202 -> 2) [A202 1, A202 2; A202 1, C202 2; A202 1, B202; C202 1, A202 2; C202 1, C202 2; C202 1, B202; B202, A202 2; B202, C202 2; B202, B202])
let () = print_newline ()

module M203_0 = struct type t = A203 | B203 of int end
module M203_1 = struct type t = A203 of int | C203 of int | B203 of int end
let () = M203_0.(go [A203; B203 5] (function A203 -> 0 | B203 n -> n + 1) [A203, A203; A203, B203 2; B203 1, A203; B203 1, B203 2])
let () = M203_1.(go [A203 5; C203 5; B203 5] (function A203 n -> n + 0 | C203 n -> n + 1 | B203 n -> n + 2) [A203 1, A203 2; A203 1, C203 2; A203 1, B203 2; C203 1, A203 2; C203 1, C203 2; C203 1, B203 2; B203 1, A203 2; B203 1, C203 2; B203 1, B203 2])
let () = print_newline ()

module M204_0 = struct type t = A204 | B204 of int end
module M204_1 = struct type t = B204 | A204 | C204 end
let () = M204_0.(go [A204; B204 5] (function A204 -> 0 | B204 n -> n + 1) [A204, A204; A204, B204 2; B204 1, A204; B204 1, B204 2])
let () = M204_1.(go [B204; A204; C204] (function B204 -> 0 | A204 -> 1 | C204 -> 2) [B204, B204; B204, A204; B204, C204; A204, B204; A204, A204; A204, C204; C204, B204; C204, A204; C204, C204])
let () = print_newline ()

module M205_0 = struct type t = A205 | B205 of int end
module M205_1 = struct type t = B205 | A205 | C205 of int end
let () = M205_0.(go [A205; B205 5] (function A205 -> 0 | B205 n -> n + 1) [A205, A205; A205, B205 2; B205 1, A205; B205 1, B205 2])
let () = M205_1.(go [B205; A205; C205 5] (function B205 -> 0 | A205 -> 1 | C205 n -> n + 2) [B205, B205; B205, A205; B205, C205 2; A205, B205; A205, A205; A205, C205 2; C205 1, B205; C205 1, A205; C205 1, C205 2])
let () = print_newline ()

module M206_0 = struct type t = A206 | B206 of int end
module M206_1 = struct type t = B206 | A206 of int | C206 end
let () = M206_0.(go [A206; B206 5] (function A206 -> 0 | B206 n -> n + 1) [A206, A206; A206, B206 2; B206 1, A206; B206 1, B206 2])
let () = M206_1.(go [B206; A206 5; C206] (function B206 -> 0 | A206 n -> n + 1 | C206 -> 2) [B206, B206; B206, A206 2; B206, C206; A206 1, B206; A206 1, A206 2; A206 1, C206; C206, B206; C206, A206 2; C206, C206])
let () = print_newline ()

module M207_0 = struct type t = A207 | B207 of int end
module M207_1 = struct type t = B207 | A207 of int | C207 of int end
let () = M207_0.(go [A207; B207 5] (function A207 -> 0 | B207 n -> n + 1) [A207, A207; A207, B207 2; B207 1, A207; B207 1, B207 2])
let () = M207_1.(go [B207; A207 5; C207 5] (function B207 -> 0 | A207 n -> n + 1 | C207 n -> n + 2) [B207, B207; B207, A207 2; B207, C207 2; A207 1, B207; A207 1, A207 2; A207 1, C207 2; C207 1, B207; C207 1, A207 2; C207 1, C207 2])
let () = print_newline ()

module M208_0 = struct type t = A208 | B208 of int end
module M208_1 = struct type t = B208 of int | A208 | C208 end
let () = M208_0.(go [A208; B208 5] (function A208 -> 0 | B208 n -> n + 1) [A208, A208; A208, B208 2; B208 1, A208; B208 1, B208 2])
let () = M208_1.(go [B208 5; A208; C208] (function B208 n -> n + 0 | A208 -> 1 | C208 -> 2) [B208 1, B208 2; B208 1, A208; B208 1, C208; A208, B208 2; A208, A208; A208, C208; C208, B208 2; C208, A208; C208, C208])
let () = print_newline ()

module M209_0 = struct type t = A209 | B209 of int end
module M209_1 = struct type t = B209 of int | A209 | C209 of int end
let () = M209_0.(go [A209; B209 5] (function A209 -> 0 | B209 n -> n + 1) [A209, A209; A209, B209 2; B209 1, A209; B209 1, B209 2])
let () = M209_1.(go [B209 5; A209; C209 5] (function B209 n -> n + 0 | A209 -> 1 | C209 n -> n + 2) [B209 1, B209 2; B209 1, A209; B209 1, C209 2; A209, B209 2; A209, A209; A209, C209 2; C209 1, B209 2; C209 1, A209; C209 1, C209 2])
let () = print_newline ()

module M210_0 = struct type t = A210 | B210 of int end
module M210_1 = struct type t = B210 of int | A210 of int | C210 end
let () = M210_0.(go [A210; B210 5] (function A210 -> 0 | B210 n -> n + 1) [A210, A210; A210, B210 2; B210 1, A210; B210 1, B210 2])
let () = M210_1.(go [B210 5; A210 5; C210] (function B210 n -> n + 0 | A210 n -> n + 1 | C210 -> 2) [B210 1, B210 2; B210 1, A210 2; B210 1, C210; A210 1, B210 2; A210 1, A210 2; A210 1, C210; C210, B210 2; C210, A210 2; C210, C210])
let () = print_newline ()

module M211_0 = struct type t = A211 | B211 of int end
module M211_1 = struct type t = B211 of int | A211 of int | C211 of int end
let () = M211_0.(go [A211; B211 5] (function A211 -> 0 | B211 n -> n + 1) [A211, A211; A211, B211 2; B211 1, A211; B211 1, B211 2])
let () = M211_1.(go [B211 5; A211 5; C211 5] (function B211 n -> n + 0 | A211 n -> n + 1 | C211 n -> n + 2) [B211 1, B211 2; B211 1, A211 2; B211 1, C211 2; A211 1, B211 2; A211 1, A211 2; A211 1, C211 2; C211 1, B211 2; C211 1, A211 2; C211 1, C211 2])
let () = print_newline ()

module M212_0 = struct type t = A212 | B212 of int end
module M212_1 = struct type t = B212 | C212 | A212 end
let () = M212_0.(go [A212; B212 5] (function A212 -> 0 | B212 n -> n + 1) [A212, A212; A212, B212 2; B212 1, A212; B212 1, B212 2])
let () = M212_1.(go [B212; C212; A212] (function B212 -> 0 | C212 -> 1 | A212 -> 2) [B212, B212; B212, C212; B212, A212; C212, B212; C212, C212; C212, A212; A212, B212; A212, C212; A212, A212])
let () = print_newline ()

module M213_0 = struct type t = A213 | B213 of int end
module M213_1 = struct type t = B213 | C213 | A213 of int end
let () = M213_0.(go [A213; B213 5] (function A213 -> 0 | B213 n -> n + 1) [A213, A213; A213, B213 2; B213 1, A213; B213 1, B213 2])
let () = M213_1.(go [B213; C213; A213 5] (function B213 -> 0 | C213 -> 1 | A213 n -> n + 2) [B213, B213; B213, C213; B213, A213 2; C213, B213; C213, C213; C213, A213 2; A213 1, B213; A213 1, C213; A213 1, A213 2])
let () = print_newline ()

module M214_0 = struct type t = A214 | B214 of int end
module M214_1 = struct type t = B214 | C214 of int | A214 end
let () = M214_0.(go [A214; B214 5] (function A214 -> 0 | B214 n -> n + 1) [A214, A214; A214, B214 2; B214 1, A214; B214 1, B214 2])
let () = M214_1.(go [B214; C214 5; A214] (function B214 -> 0 | C214 n -> n + 1 | A214 -> 2) [B214, B214; B214, C214 2; B214, A214; C214 1, B214; C214 1, C214 2; C214 1, A214; A214, B214; A214, C214 2; A214, A214])
let () = print_newline ()

module M215_0 = struct type t = A215 | B215 of int end
module M215_1 = struct type t = B215 | C215 of int | A215 of int end
let () = M215_0.(go [A215; B215 5] (function A215 -> 0 | B215 n -> n + 1) [A215, A215; A215, B215 2; B215 1, A215; B215 1, B215 2])
let () = M215_1.(go [B215; C215 5; A215 5] (function B215 -> 0 | C215 n -> n + 1 | A215 n -> n + 2) [B215, B215; B215, C215 2; B215, A215 2; C215 1, B215; C215 1, C215 2; C215 1, A215 2; A215 1, B215; A215 1, C215 2; A215 1, A215 2])
let () = print_newline ()

module M216_0 = struct type t = A216 | B216 of int end
module M216_1 = struct type t = B216 of int | C216 | A216 end
let () = M216_0.(go [A216; B216 5] (function A216 -> 0 | B216 n -> n + 1) [A216, A216; A216, B216 2; B216 1, A216; B216 1, B216 2])
let () = M216_1.(go [B216 5; C216; A216] (function B216 n -> n + 0 | C216 -> 1 | A216 -> 2) [B216 1, B216 2; B216 1, C216; B216 1, A216; C216, B216 2; C216, C216; C216, A216; A216, B216 2; A216, C216; A216, A216])
let () = print_newline ()

module M217_0 = struct type t = A217 | B217 of int end
module M217_1 = struct type t = B217 of int | C217 | A217 of int end
let () = M217_0.(go [A217; B217 5] (function A217 -> 0 | B217 n -> n + 1) [A217, A217; A217, B217 2; B217 1, A217; B217 1, B217 2])
let () = M217_1.(go [B217 5; C217; A217 5] (function B217 n -> n + 0 | C217 -> 1 | A217 n -> n + 2) [B217 1, B217 2; B217 1, C217; B217 1, A217 2; C217, B217 2; C217, C217; C217, A217 2; A217 1, B217 2; A217 1, C217; A217 1, A217 2])
let () = print_newline ()

module M218_0 = struct type t = A218 | B218 of int end
module M218_1 = struct type t = B218 of int | C218 of int | A218 end
let () = M218_0.(go [A218; B218 5] (function A218 -> 0 | B218 n -> n + 1) [A218, A218; A218, B218 2; B218 1, A218; B218 1, B218 2])
let () = M218_1.(go [B218 5; C218 5; A218] (function B218 n -> n + 0 | C218 n -> n + 1 | A218 -> 2) [B218 1, B218 2; B218 1, C218 2; B218 1, A218; C218 1, B218 2; C218 1, C218 2; C218 1, A218; A218, B218 2; A218, C218 2; A218, A218])
let () = print_newline ()

module M219_0 = struct type t = A219 | B219 of int end
module M219_1 = struct type t = B219 of int | C219 of int | A219 of int end
let () = M219_0.(go [A219; B219 5] (function A219 -> 0 | B219 n -> n + 1) [A219, A219; A219, B219 2; B219 1, A219; B219 1, B219 2])
let () = M219_1.(go [B219 5; C219 5; A219 5] (function B219 n -> n + 0 | C219 n -> n + 1 | A219 n -> n + 2) [B219 1, B219 2; B219 1, C219 2; B219 1, A219 2; C219 1, B219 2; C219 1, C219 2; C219 1, A219 2; A219 1, B219 2; A219 1, C219 2; A219 1, A219 2])
let () = print_newline ()

module M220_0 = struct type t = A220 | B220 of int end
module M220_1 = struct type t = C220 | A220 | B220 end
let () = M220_0.(go [A220; B220 5] (function A220 -> 0 | B220 n -> n + 1) [A220, A220; A220, B220 2; B220 1, A220; B220 1, B220 2])
let () = M220_1.(go [C220; A220; B220] (function C220 -> 0 | A220 -> 1 | B220 -> 2) [C220, C220; C220, A220; C220, B220; A220, C220; A220, A220; A220, B220; B220, C220; B220, A220; B220, B220])
let () = print_newline ()

module M221_0 = struct type t = A221 | B221 of int end
module M221_1 = struct type t = C221 | A221 | B221 of int end
let () = M221_0.(go [A221; B221 5] (function A221 -> 0 | B221 n -> n + 1) [A221, A221; A221, B221 2; B221 1, A221; B221 1, B221 2])
let () = M221_1.(go [C221; A221; B221 5] (function C221 -> 0 | A221 -> 1 | B221 n -> n + 2) [C221, C221; C221, A221; C221, B221 2; A221, C221; A221, A221; A221, B221 2; B221 1, C221; B221 1, A221; B221 1, B221 2])
let () = print_newline ()

module M222_0 = struct type t = A222 | B222 of int end
module M222_1 = struct type t = C222 | A222 of int | B222 end
let () = M222_0.(go [A222; B222 5] (function A222 -> 0 | B222 n -> n + 1) [A222, A222; A222, B222 2; B222 1, A222; B222 1, B222 2])
let () = M222_1.(go [C222; A222 5; B222] (function C222 -> 0 | A222 n -> n + 1 | B222 -> 2) [C222, C222; C222, A222 2; C222, B222; A222 1, C222; A222 1, A222 2; A222 1, B222; B222, C222; B222, A222 2; B222, B222])
let () = print_newline ()

module M223_0 = struct type t = A223 | B223 of int end
module M223_1 = struct type t = C223 | A223 of int | B223 of int end
let () = M223_0.(go [A223; B223 5] (function A223 -> 0 | B223 n -> n + 1) [A223, A223; A223, B223 2; B223 1, A223; B223 1, B223 2])
let () = M223_1.(go [C223; A223 5; B223 5] (function C223 -> 0 | A223 n -> n + 1 | B223 n -> n + 2) [C223, C223; C223, A223 2; C223, B223 2; A223 1, C223; A223 1, A223 2; A223 1, B223 2; B223 1, C223; B223 1, A223 2; B223 1, B223 2])
let () = print_newline ()

module M224_0 = struct type t = A224 | B224 of int end
module M224_1 = struct type t = C224 of int | A224 | B224 end
let () = M224_0.(go [A224; B224 5] (function A224 -> 0 | B224 n -> n + 1) [A224, A224; A224, B224 2; B224 1, A224; B224 1, B224 2])
let () = M224_1.(go [C224 5; A224; B224] (function C224 n -> n + 0 | A224 -> 1 | B224 -> 2) [C224 1, C224 2; C224 1, A224; C224 1, B224; A224, C224 2; A224, A224; A224, B224; B224, C224 2; B224, A224; B224, B224])
let () = print_newline ()

module M225_0 = struct type t = A225 | B225 of int end
module M225_1 = struct type t = C225 of int | A225 | B225 of int end
let () = M225_0.(go [A225; B225 5] (function A225 -> 0 | B225 n -> n + 1) [A225, A225; A225, B225 2; B225 1, A225; B225 1, B225 2])
let () = M225_1.(go [C225 5; A225; B225 5] (function C225 n -> n + 0 | A225 -> 1 | B225 n -> n + 2) [C225 1, C225 2; C225 1, A225; C225 1, B225 2; A225, C225 2; A225, A225; A225, B225 2; B225 1, C225 2; B225 1, A225; B225 1, B225 2])
let () = print_newline ()

module M226_0 = struct type t = A226 | B226 of int end
module M226_1 = struct type t = C226 of int | A226 of int | B226 end
let () = M226_0.(go [A226; B226 5] (function A226 -> 0 | B226 n -> n + 1) [A226, A226; A226, B226 2; B226 1, A226; B226 1, B226 2])
let () = M226_1.(go [C226 5; A226 5; B226] (function C226 n -> n + 0 | A226 n -> n + 1 | B226 -> 2) [C226 1, C226 2; C226 1, A226 2; C226 1, B226; A226 1, C226 2; A226 1, A226 2; A226 1, B226; B226, C226 2; B226, A226 2; B226, B226])
let () = print_newline ()

module M227_0 = struct type t = A227 | B227 of int end
module M227_1 = struct type t = C227 of int | A227 of int | B227 of int end
let () = M227_0.(go [A227; B227 5] (function A227 -> 0 | B227 n -> n + 1) [A227, A227; A227, B227 2; B227 1, A227; B227 1, B227 2])
let () = M227_1.(go [C227 5; A227 5; B227 5] (function C227 n -> n + 0 | A227 n -> n + 1 | B227 n -> n + 2) [C227 1, C227 2; C227 1, A227 2; C227 1, B227 2; A227 1, C227 2; A227 1, A227 2; A227 1, B227 2; B227 1, C227 2; B227 1, A227 2; B227 1, B227 2])
let () = print_newline ()

module M228_0 = struct type t = A228 | B228 of int end
module M228_1 = struct type t = C228 | B228 | A228 end
let () = M228_0.(go [A228; B228 5] (function A228 -> 0 | B228 n -> n + 1) [A228, A228; A228, B228 2; B228 1, A228; B228 1, B228 2])
let () = M228_1.(go [C228; B228; A228] (function C228 -> 0 | B228 -> 1 | A228 -> 2) [C228, C228; C228, B228; C228, A228; B228, C228; B228, B228; B228, A228; A228, C228; A228, B228; A228, A228])
let () = print_newline ()

module M229_0 = struct type t = A229 | B229 of int end
module M229_1 = struct type t = C229 | B229 | A229 of int end
let () = M229_0.(go [A229; B229 5] (function A229 -> 0 | B229 n -> n + 1) [A229, A229; A229, B229 2; B229 1, A229; B229 1, B229 2])
let () = M229_1.(go [C229; B229; A229 5] (function C229 -> 0 | B229 -> 1 | A229 n -> n + 2) [C229, C229; C229, B229; C229, A229 2; B229, C229; B229, B229; B229, A229 2; A229 1, C229; A229 1, B229; A229 1, A229 2])
let () = print_newline ()

module M230_0 = struct type t = A230 | B230 of int end
module M230_1 = struct type t = C230 | B230 of int | A230 end
let () = M230_0.(go [A230; B230 5] (function A230 -> 0 | B230 n -> n + 1) [A230, A230; A230, B230 2; B230 1, A230; B230 1, B230 2])
let () = M230_1.(go [C230; B230 5; A230] (function C230 -> 0 | B230 n -> n + 1 | A230 -> 2) [C230, C230; C230, B230 2; C230, A230; B230 1, C230; B230 1, B230 2; B230 1, A230; A230, C230; A230, B230 2; A230, A230])
let () = print_newline ()

module M231_0 = struct type t = A231 | B231 of int end
module M231_1 = struct type t = C231 | B231 of int | A231 of int end
let () = M231_0.(go [A231; B231 5] (function A231 -> 0 | B231 n -> n + 1) [A231, A231; A231, B231 2; B231 1, A231; B231 1, B231 2])
let () = M231_1.(go [C231; B231 5; A231 5] (function C231 -> 0 | B231 n -> n + 1 | A231 n -> n + 2) [C231, C231; C231, B231 2; C231, A231 2; B231 1, C231; B231 1, B231 2; B231 1, A231 2; A231 1, C231; A231 1, B231 2; A231 1, A231 2])
let () = print_newline ()

module M232_0 = struct type t = A232 | B232 of int end
module M232_1 = struct type t = C232 of int | B232 | A232 end
let () = M232_0.(go [A232; B232 5] (function A232 -> 0 | B232 n -> n + 1) [A232, A232; A232, B232 2; B232 1, A232; B232 1, B232 2])
let () = M232_1.(go [C232 5; B232; A232] (function C232 n -> n + 0 | B232 -> 1 | A232 -> 2) [C232 1, C232 2; C232 1, B232; C232 1, A232; B232, C232 2; B232, B232; B232, A232; A232, C232 2; A232, B232; A232, A232])
let () = print_newline ()

module M233_0 = struct type t = A233 | B233 of int end
module M233_1 = struct type t = C233 of int | B233 | A233 of int end
let () = M233_0.(go [A233; B233 5] (function A233 -> 0 | B233 n -> n + 1) [A233, A233; A233, B233 2; B233 1, A233; B233 1, B233 2])
let () = M233_1.(go [C233 5; B233; A233 5] (function C233 n -> n + 0 | B233 -> 1 | A233 n -> n + 2) [C233 1, C233 2; C233 1, B233; C233 1, A233 2; B233, C233 2; B233, B233; B233, A233 2; A233 1, C233 2; A233 1, B233; A233 1, A233 2])
let () = print_newline ()

module M234_0 = struct type t = A234 | B234 of int end
module M234_1 = struct type t = C234 of int | B234 of int | A234 end
let () = M234_0.(go [A234; B234 5] (function A234 -> 0 | B234 n -> n + 1) [A234, A234; A234, B234 2; B234 1, A234; B234 1, B234 2])
let () = M234_1.(go [C234 5; B234 5; A234] (function C234 n -> n + 0 | B234 n -> n + 1 | A234 -> 2) [C234 1, C234 2; C234 1, B234 2; C234 1, A234; B234 1, C234 2; B234 1, B234 2; B234 1, A234; A234, C234 2; A234, B234 2; A234, A234])
let () = print_newline ()

module M235_0 = struct type t = A235 | B235 of int end
module M235_1 = struct type t = C235 of int | B235 of int | A235 of int end
let () = M235_0.(go [A235; B235 5] (function A235 -> 0 | B235 n -> n + 1) [A235, A235; A235, B235 2; B235 1, A235; B235 1, B235 2])
let () = M235_1.(go [C235 5; B235 5; A235 5] (function C235 n -> n + 0 | B235 n -> n + 1 | A235 n -> n + 2) [C235 1, C235 2; C235 1, B235 2; C235 1, A235 2; B235 1, C235 2; B235 1, B235 2; B235 1, A235 2; A235 1, C235 2; A235 1, B235 2; A235 1, A235 2])
let () = print_newline ()

module M236_0 = struct type t = A236 of int | B236 end
module M236_1 = struct type t = A236 end
let () = M236_0.(go [A236 5; B236] (function A236 n -> n + 0 | B236 -> 1) [A236 1, A236 2; A236 1, B236; B236, A236 2; B236, B236])
let () = M236_1.(go [A236] (function A236 -> 0) [A236, A236])
let () = print_newline ()

module M237_0 = struct type t = A237 of int | B237 end
module M237_1 = struct type t = A237 of int end
let () = M237_0.(go [A237 5; B237] (function A237 n -> n + 0 | B237 -> 1) [A237 1, A237 2; A237 1, B237; B237, A237 2; B237, B237])
let () = M237_1.(go [A237 5] (function A237 n -> n + 0) [A237 1, A237 2])
let () = print_newline ()

module M238_0 = struct type t = A238 of int | B238 end
module M238_1 = struct type t = B238 end
let () = M238_0.(go [A238 5; B238] (function A238 n -> n + 0 | B238 -> 1) [A238 1, A238 2; A238 1, B238; B238, A238 2; B238, B238])
let () = M238_1.(go [B238] (function B238 -> 0) [B238, B238])
let () = print_newline ()

module M239_0 = struct type t = A239 of int | B239 end
module M239_1 = struct type t = B239 of int end
let () = M239_0.(go [A239 5; B239] (function A239 n -> n + 0 | B239 -> 1) [A239 1, A239 2; A239 1, B239; B239, A239 2; B239, B239])
let () = M239_1.(go [B239 5] (function B239 n -> n + 0) [B239 1, B239 2])
let () = print_newline ()

module M240_0 = struct type t = A240 of int | B240 end
module M240_1 = struct type t = C240 end
let () = M240_0.(go [A240 5; B240] (function A240 n -> n + 0 | B240 -> 1) [A240 1, A240 2; A240 1, B240; B240, A240 2; B240, B240])
let () = M240_1.(go [C240] (function C240 -> 0) [C240, C240])
let () = print_newline ()

module M241_0 = struct type t = A241 of int | B241 end
module M241_1 = struct type t = C241 of int end
let () = M241_0.(go [A241 5; B241] (function A241 n -> n + 0 | B241 -> 1) [A241 1, A241 2; A241 1, B241; B241, A241 2; B241, B241])
let () = M241_1.(go [C241 5] (function C241 n -> n + 0) [C241 1, C241 2])
let () = print_newline ()

module M242_0 = struct type t = A242 of int | B242 end
module M242_1 = struct type t = A242 | B242 end
let () = M242_0.(go [A242 5; B242] (function A242 n -> n + 0 | B242 -> 1) [A242 1, A242 2; A242 1, B242; B242, A242 2; B242, B242])
let () = M242_1.(go [A242; B242] (function A242 -> 0 | B242 -> 1) [A242, A242; A242, B242; B242, A242; B242, B242])
let () = print_newline ()

module M243_0 = struct type t = A243 of int | B243 end
module M243_1 = struct type t = A243 | B243 of int end
let () = M243_0.(go [A243 5; B243] (function A243 n -> n + 0 | B243 -> 1) [A243 1, A243 2; A243 1, B243; B243, A243 2; B243, B243])
let () = M243_1.(go [A243; B243 5] (function A243 -> 0 | B243 n -> n + 1) [A243, A243; A243, B243 2; B243 1, A243; B243 1, B243 2])
let () = print_newline ()

module M244_0 = struct type t = A244 of int | B244 end
module M244_1 = struct type t = A244 of int | B244 end
let () = M244_0.(go [A244 5; B244] (function A244 n -> n + 0 | B244 -> 1) [A244 1, A244 2; A244 1, B244; B244, A244 2; B244, B244])
let () = M244_1.(go [A244 5; B244] (function A244 n -> n + 0 | B244 -> 1) [A244 1, A244 2; A244 1, B244; B244, A244 2; B244, B244])
let () = print_newline ()

module M245_0 = struct type t = A245 of int | B245 end
module M245_1 = struct type t = A245 of int | B245 of int end
let () = M245_0.(go [A245 5; B245] (function A245 n -> n + 0 | B245 -> 1) [A245 1, A245 2; A245 1, B245; B245, A245 2; B245, B245])
let () = M245_1.(go [A245 5; B245 5] (function A245 n -> n + 0 | B245 n -> n + 1) [A245 1, A245 2; A245 1, B245 2; B245 1, A245 2; B245 1, B245 2])
let () = print_newline ()

module M246_0 = struct type t = A246 of int | B246 end
module M246_1 = struct type t = A246 | C246 end
let () = M246_0.(go [A246 5; B246] (function A246 n -> n + 0 | B246 -> 1) [A246 1, A246 2; A246 1, B246; B246, A246 2; B246, B246])
let () = M246_1.(go [A246; C246] (function A246 -> 0 | C246 -> 1) [A246, A246; A246, C246; C246, A246; C246, C246])
let () = print_newline ()

module M247_0 = struct type t = A247 of int | B247 end
module M247_1 = struct type t = A247 | C247 of int end
let () = M247_0.(go [A247 5; B247] (function A247 n -> n + 0 | B247 -> 1) [A247 1, A247 2; A247 1, B247; B247, A247 2; B247, B247])
let () = M247_1.(go [A247; C247 5] (function A247 -> 0 | C247 n -> n + 1) [A247, A247; A247, C247 2; C247 1, A247; C247 1, C247 2])
let () = print_newline ()

module M248_0 = struct type t = A248 of int | B248 end
module M248_1 = struct type t = A248 of int | C248 end
let () = M248_0.(go [A248 5; B248] (function A248 n -> n + 0 | B248 -> 1) [A248 1, A248 2; A248 1, B248; B248, A248 2; B248, B248])
let () = M248_1.(go [A248 5; C248] (function A248 n -> n + 0 | C248 -> 1) [A248 1, A248 2; A248 1, C248; C248, A248 2; C248, C248])
let () = print_newline ()

module M249_0 = struct type t = A249 of int | B249 end
module M249_1 = struct type t = A249 of int | C249 of int end
let () = M249_0.(go [A249 5; B249] (function A249 n -> n + 0 | B249 -> 1) [A249 1, A249 2; A249 1, B249; B249, A249 2; B249, B249])
let () = M249_1.(go [A249 5; C249 5] (function A249 n -> n + 0 | C249 n -> n + 1) [A249 1, A249 2; A249 1, C249 2; C249 1, A249 2; C249 1, C249 2])
let () = print_newline ()

module M250_0 = struct type t = A250 of int | B250 end
module M250_1 = struct type t = B250 | A250 end
let () = M250_0.(go [A250 5; B250] (function A250 n -> n + 0 | B250 -> 1) [A250 1, A250 2; A250 1, B250; B250, A250 2; B250, B250])
let () = M250_1.(go [B250; A250] (function B250 -> 0 | A250 -> 1) [B250, B250; B250, A250; A250, B250; A250, A250])
let () = print_newline ()

module M251_0 = struct type t = A251 of int | B251 end
module M251_1 = struct type t = B251 | A251 of int end
let () = M251_0.(go [A251 5; B251] (function A251 n -> n + 0 | B251 -> 1) [A251 1, A251 2; A251 1, B251; B251, A251 2; B251, B251])
let () = M251_1.(go [B251; A251 5] (function B251 -> 0 | A251 n -> n + 1) [B251, B251; B251, A251 2; A251 1, B251; A251 1, A251 2])
let () = print_newline ()

module M252_0 = struct type t = A252 of int | B252 end
module M252_1 = struct type t = B252 of int | A252 end
let () = M252_0.(go [A252 5; B252] (function A252 n -> n + 0 | B252 -> 1) [A252 1, A252 2; A252 1, B252; B252, A252 2; B252, B252])
let () = M252_1.(go [B252 5; A252] (function B252 n -> n + 0 | A252 -> 1) [B252 1, B252 2; B252 1, A252; A252, B252 2; A252, A252])
let () = print_newline ()

module M253_0 = struct type t = A253 of int | B253 end
module M253_1 = struct type t = B253 of int | A253 of int end
let () = M253_0.(go [A253 5; B253] (function A253 n -> n + 0 | B253 -> 1) [A253 1, A253 2; A253 1, B253; B253, A253 2; B253, B253])
let () = M253_1.(go [B253 5; A253 5] (function B253 n -> n + 0 | A253 n -> n + 1) [B253 1, B253 2; B253 1, A253 2; A253 1, B253 2; A253 1, A253 2])
let () = print_newline ()

module M254_0 = struct type t = A254 of int | B254 end
module M254_1 = struct type t = B254 | C254 end
let () = M254_0.(go [A254 5; B254] (function A254 n -> n + 0 | B254 -> 1) [A254 1, A254 2; A254 1, B254; B254, A254 2; B254, B254])
let () = M254_1.(go [B254; C254] (function B254 -> 0 | C254 -> 1) [B254, B254; B254, C254; C254, B254; C254, C254])
let () = print_newline ()

module M255_0 = struct type t = A255 of int | B255 end
module M255_1 = struct type t = B255 | C255 of int end
let () = M255_0.(go [A255 5; B255] (function A255 n -> n + 0 | B255 -> 1) [A255 1, A255 2; A255 1, B255; B255, A255 2; B255, B255])
let () = M255_1.(go [B255; C255 5] (function B255 -> 0 | C255 n -> n + 1) [B255, B255; B255, C255 2; C255 1, B255; C255 1, C255 2])
let () = print_newline ()

module M256_0 = struct type t = A256 of int | B256 end
module M256_1 = struct type t = B256 of int | C256 end
let () = M256_0.(go [A256 5; B256] (function A256 n -> n + 0 | B256 -> 1) [A256 1, A256 2; A256 1, B256; B256, A256 2; B256, B256])
let () = M256_1.(go [B256 5; C256] (function B256 n -> n + 0 | C256 -> 1) [B256 1, B256 2; B256 1, C256; C256, B256 2; C256, C256])
let () = print_newline ()

module M257_0 = struct type t = A257 of int | B257 end
module M257_1 = struct type t = B257 of int | C257 of int end
let () = M257_0.(go [A257 5; B257] (function A257 n -> n + 0 | B257 -> 1) [A257 1, A257 2; A257 1, B257; B257, A257 2; B257, B257])
let () = M257_1.(go [B257 5; C257 5] (function B257 n -> n + 0 | C257 n -> n + 1) [B257 1, B257 2; B257 1, C257 2; C257 1, B257 2; C257 1, C257 2])
let () = print_newline ()

module M258_0 = struct type t = A258 of int | B258 end
module M258_1 = struct type t = C258 | A258 end
let () = M258_0.(go [A258 5; B258] (function A258 n -> n + 0 | B258 -> 1) [A258 1, A258 2; A258 1, B258; B258, A258 2; B258, B258])
let () = M258_1.(go [C258; A258] (function C258 -> 0 | A258 -> 1) [C258, C258; C258, A258; A258, C258; A258, A258])
let () = print_newline ()

module M259_0 = struct type t = A259 of int | B259 end
module M259_1 = struct type t = C259 | A259 of int end
let () = M259_0.(go [A259 5; B259] (function A259 n -> n + 0 | B259 -> 1) [A259 1, A259 2; A259 1, B259; B259, A259 2; B259, B259])
let () = M259_1.(go [C259; A259 5] (function C259 -> 0 | A259 n -> n + 1) [C259, C259; C259, A259 2; A259 1, C259; A259 1, A259 2])
let () = print_newline ()

module M260_0 = struct type t = A260 of int | B260 end
module M260_1 = struct type t = C260 of int | A260 end
let () = M260_0.(go [A260 5; B260] (function A260 n -> n + 0 | B260 -> 1) [A260 1, A260 2; A260 1, B260; B260, A260 2; B260, B260])
let () = M260_1.(go [C260 5; A260] (function C260 n -> n + 0 | A260 -> 1) [C260 1, C260 2; C260 1, A260; A260, C260 2; A260, A260])
let () = print_newline ()

module M261_0 = struct type t = A261 of int | B261 end
module M261_1 = struct type t = C261 of int | A261 of int end
let () = M261_0.(go [A261 5; B261] (function A261 n -> n + 0 | B261 -> 1) [A261 1, A261 2; A261 1, B261; B261, A261 2; B261, B261])
let () = M261_1.(go [C261 5; A261 5] (function C261 n -> n + 0 | A261 n -> n + 1) [C261 1, C261 2; C261 1, A261 2; A261 1, C261 2; A261 1, A261 2])
let () = print_newline ()

module M262_0 = struct type t = A262 of int | B262 end
module M262_1 = struct type t = C262 | B262 end
let () = M262_0.(go [A262 5; B262] (function A262 n -> n + 0 | B262 -> 1) [A262 1, A262 2; A262 1, B262; B262, A262 2; B262, B262])
let () = M262_1.(go [C262; B262] (function C262 -> 0 | B262 -> 1) [C262, C262; C262, B262; B262, C262; B262, B262])
let () = print_newline ()

module M263_0 = struct type t = A263 of int | B263 end
module M263_1 = struct type t = C263 | B263 of int end
let () = M263_0.(go [A263 5; B263] (function A263 n -> n + 0 | B263 -> 1) [A263 1, A263 2; A263 1, B263; B263, A263 2; B263, B263])
let () = M263_1.(go [C263; B263 5] (function C263 -> 0 | B263 n -> n + 1) [C263, C263; C263, B263 2; B263 1, C263; B263 1, B263 2])
let () = print_newline ()

module M264_0 = struct type t = A264 of int | B264 end
module M264_1 = struct type t = C264 of int | B264 end
let () = M264_0.(go [A264 5; B264] (function A264 n -> n + 0 | B264 -> 1) [A264 1, A264 2; A264 1, B264; B264, A264 2; B264, B264])
let () = M264_1.(go [C264 5; B264] (function C264 n -> n + 0 | B264 -> 1) [C264 1, C264 2; C264 1, B264; B264, C264 2; B264, B264])
let () = print_newline ()

module M265_0 = struct type t = A265 of int | B265 end
module M265_1 = struct type t = C265 of int | B265 of int end
let () = M265_0.(go [A265 5; B265] (function A265 n -> n + 0 | B265 -> 1) [A265 1, A265 2; A265 1, B265; B265, A265 2; B265, B265])
let () = M265_1.(go [C265 5; B265 5] (function C265 n -> n + 0 | B265 n -> n + 1) [C265 1, C265 2; C265 1, B265 2; B265 1, C265 2; B265 1, B265 2])
let () = print_newline ()

module M266_0 = struct type t = A266 of int | B266 end
module M266_1 = struct type t = A266 | B266 | C266 end
let () = M266_0.(go [A266 5; B266] (function A266 n -> n + 0 | B266 -> 1) [A266 1, A266 2; A266 1, B266; B266, A266 2; B266, B266])
let () = M266_1.(go [A266; B266; C266] (function A266 -> 0 | B266 -> 1 | C266 -> 2) [A266, A266; A266, B266; A266, C266; B266, A266; B266, B266; B266, C266; C266, A266; C266, B266; C266, C266])
let () = print_newline ()

module M267_0 = struct type t = A267 of int | B267 end
module M267_1 = struct type t = A267 | B267 | C267 of int end
let () = M267_0.(go [A267 5; B267] (function A267 n -> n + 0 | B267 -> 1) [A267 1, A267 2; A267 1, B267; B267, A267 2; B267, B267])
let () = M267_1.(go [A267; B267; C267 5] (function A267 -> 0 | B267 -> 1 | C267 n -> n + 2) [A267, A267; A267, B267; A267, C267 2; B267, A267; B267, B267; B267, C267 2; C267 1, A267; C267 1, B267; C267 1, C267 2])
let () = print_newline ()

module M268_0 = struct type t = A268 of int | B268 end
module M268_1 = struct type t = A268 | B268 of int | C268 end
let () = M268_0.(go [A268 5; B268] (function A268 n -> n + 0 | B268 -> 1) [A268 1, A268 2; A268 1, B268; B268, A268 2; B268, B268])
let () = M268_1.(go [A268; B268 5; C268] (function A268 -> 0 | B268 n -> n + 1 | C268 -> 2) [A268, A268; A268, B268 2; A268, C268; B268 1, A268; B268 1, B268 2; B268 1, C268; C268, A268; C268, B268 2; C268, C268])
let () = print_newline ()

module M269_0 = struct type t = A269 of int | B269 end
module M269_1 = struct type t = A269 | B269 of int | C269 of int end
let () = M269_0.(go [A269 5; B269] (function A269 n -> n + 0 | B269 -> 1) [A269 1, A269 2; A269 1, B269; B269, A269 2; B269, B269])
let () = M269_1.(go [A269; B269 5; C269 5] (function A269 -> 0 | B269 n -> n + 1 | C269 n -> n + 2) [A269, A269; A269, B269 2; A269, C269 2; B269 1, A269; B269 1, B269 2; B269 1, C269 2; C269 1, A269; C269 1, B269 2; C269 1, C269 2])
let () = print_newline ()

module M270_0 = struct type t = A270 of int | B270 end
module M270_1 = struct type t = A270 of int | B270 | C270 end
let () = M270_0.(go [A270 5; B270] (function A270 n -> n + 0 | B270 -> 1) [A270 1, A270 2; A270 1, B270; B270, A270 2; B270, B270])
let () = M270_1.(go [A270 5; B270; C270] (function A270 n -> n + 0 | B270 -> 1 | C270 -> 2) [A270 1, A270 2; A270 1, B270; A270 1, C270; B270, A270 2; B270, B270; B270, C270; C270, A270 2; C270, B270; C270, C270])
let () = print_newline ()

module M271_0 = struct type t = A271 of int | B271 end
module M271_1 = struct type t = A271 of int | B271 | C271 of int end
let () = M271_0.(go [A271 5; B271] (function A271 n -> n + 0 | B271 -> 1) [A271 1, A271 2; A271 1, B271; B271, A271 2; B271, B271])
let () = M271_1.(go [A271 5; B271; C271 5] (function A271 n -> n + 0 | B271 -> 1 | C271 n -> n + 2) [A271 1, A271 2; A271 1, B271; A271 1, C271 2; B271, A271 2; B271, B271; B271, C271 2; C271 1, A271 2; C271 1, B271; C271 1, C271 2])
let () = print_newline ()

module M272_0 = struct type t = A272 of int | B272 end
module M272_1 = struct type t = A272 of int | B272 of int | C272 end
let () = M272_0.(go [A272 5; B272] (function A272 n -> n + 0 | B272 -> 1) [A272 1, A272 2; A272 1, B272; B272, A272 2; B272, B272])
let () = M272_1.(go [A272 5; B272 5; C272] (function A272 n -> n + 0 | B272 n -> n + 1 | C272 -> 2) [A272 1, A272 2; A272 1, B272 2; A272 1, C272; B272 1, A272 2; B272 1, B272 2; B272 1, C272; C272, A272 2; C272, B272 2; C272, C272])
let () = print_newline ()

module M273_0 = struct type t = A273 of int | B273 end
module M273_1 = struct type t = A273 of int | B273 of int | C273 of int end
let () = M273_0.(go [A273 5; B273] (function A273 n -> n + 0 | B273 -> 1) [A273 1, A273 2; A273 1, B273; B273, A273 2; B273, B273])
let () = M273_1.(go [A273 5; B273 5; C273 5] (function A273 n -> n + 0 | B273 n -> n + 1 | C273 n -> n + 2) [A273 1, A273 2; A273 1, B273 2; A273 1, C273 2; B273 1, A273 2; B273 1, B273 2; B273 1, C273 2; C273 1, A273 2; C273 1, B273 2; C273 1, C273 2])
let () = print_newline ()

module M274_0 = struct type t = A274 of int | B274 end
module M274_1 = struct type t = A274 | C274 | B274 end
let () = M274_0.(go [A274 5; B274] (function A274 n -> n + 0 | B274 -> 1) [A274 1, A274 2; A274 1, B274; B274, A274 2; B274, B274])
let () = M274_1.(go [A274; C274; B274] (function A274 -> 0 | C274 -> 1 | B274 -> 2) [A274, A274; A274, C274; A274, B274; C274, A274; C274, C274; C274, B274; B274, A274; B274, C274; B274, B274])
let () = print_newline ()

module M275_0 = struct type t = A275 of int | B275 end
module M275_1 = struct type t = A275 | C275 | B275 of int end
let () = M275_0.(go [A275 5; B275] (function A275 n -> n + 0 | B275 -> 1) [A275 1, A275 2; A275 1, B275; B275, A275 2; B275, B275])
let () = M275_1.(go [A275; C275; B275 5] (function A275 -> 0 | C275 -> 1 | B275 n -> n + 2) [A275, A275; A275, C275; A275, B275 2; C275, A275; C275, C275; C275, B275 2; B275 1, A275; B275 1, C275; B275 1, B275 2])
let () = print_newline ()

module M276_0 = struct type t = A276 of int | B276 end
module M276_1 = struct type t = A276 | C276 of int | B276 end
let () = M276_0.(go [A276 5; B276] (function A276 n -> n + 0 | B276 -> 1) [A276 1, A276 2; A276 1, B276; B276, A276 2; B276, B276])
let () = M276_1.(go [A276; C276 5; B276] (function A276 -> 0 | C276 n -> n + 1 | B276 -> 2) [A276, A276; A276, C276 2; A276, B276; C276 1, A276; C276 1, C276 2; C276 1, B276; B276, A276; B276, C276 2; B276, B276])
let () = print_newline ()

module M277_0 = struct type t = A277 of int | B277 end
module M277_1 = struct type t = A277 | C277 of int | B277 of int end
let () = M277_0.(go [A277 5; B277] (function A277 n -> n + 0 | B277 -> 1) [A277 1, A277 2; A277 1, B277; B277, A277 2; B277, B277])
let () = M277_1.(go [A277; C277 5; B277 5] (function A277 -> 0 | C277 n -> n + 1 | B277 n -> n + 2) [A277, A277; A277, C277 2; A277, B277 2; C277 1, A277; C277 1, C277 2; C277 1, B277 2; B277 1, A277; B277 1, C277 2; B277 1, B277 2])
let () = print_newline ()

module M278_0 = struct type t = A278 of int | B278 end
module M278_1 = struct type t = A278 of int | C278 | B278 end
let () = M278_0.(go [A278 5; B278] (function A278 n -> n + 0 | B278 -> 1) [A278 1, A278 2; A278 1, B278; B278, A278 2; B278, B278])
let () = M278_1.(go [A278 5; C278; B278] (function A278 n -> n + 0 | C278 -> 1 | B278 -> 2) [A278 1, A278 2; A278 1, C278; A278 1, B278; C278, A278 2; C278, C278; C278, B278; B278, A278 2; B278, C278; B278, B278])
let () = print_newline ()

module M279_0 = struct type t = A279 of int | B279 end
module M279_1 = struct type t = A279 of int | C279 | B279 of int end
let () = M279_0.(go [A279 5; B279] (function A279 n -> n + 0 | B279 -> 1) [A279 1, A279 2; A279 1, B279; B279, A279 2; B279, B279])
let () = M279_1.(go [A279 5; C279; B279 5] (function A279 n -> n + 0 | C279 -> 1 | B279 n -> n + 2) [A279 1, A279 2; A279 1, C279; A279 1, B279 2; C279, A279 2; C279, C279; C279, B279 2; B279 1, A279 2; B279 1, C279; B279 1, B279 2])
let () = print_newline ()

module M280_0 = struct type t = A280 of int | B280 end
module M280_1 = struct type t = A280 of int | C280 of int | B280 end
let () = M280_0.(go [A280 5; B280] (function A280 n -> n + 0 | B280 -> 1) [A280 1, A280 2; A280 1, B280; B280, A280 2; B280, B280])
let () = M280_1.(go [A280 5; C280 5; B280] (function A280 n -> n + 0 | C280 n -> n + 1 | B280 -> 2) [A280 1, A280 2; A280 1, C280 2; A280 1, B280; C280 1, A280 2; C280 1, C280 2; C280 1, B280; B280, A280 2; B280, C280 2; B280, B280])
let () = print_newline ()

module M281_0 = struct type t = A281 of int | B281 end
module M281_1 = struct type t = A281 of int | C281 of int | B281 of int end
let () = M281_0.(go [A281 5; B281] (function A281 n -> n + 0 | B281 -> 1) [A281 1, A281 2; A281 1, B281; B281, A281 2; B281, B281])
let () = M281_1.(go [A281 5; C281 5; B281 5] (function A281 n -> n + 0 | C281 n -> n + 1 | B281 n -> n + 2) [A281 1, A281 2; A281 1, C281 2; A281 1, B281 2; C281 1, A281 2; C281 1, C281 2; C281 1, B281 2; B281 1, A281 2; B281 1, C281 2; B281 1, B281 2])
let () = print_newline ()

module M282_0 = struct type t = A282 of int | B282 end
module M282_1 = struct type t = B282 | A282 | C282 end
let () = M282_0.(go [A282 5; B282] (function A282 n -> n + 0 | B282 -> 1) [A282 1, A282 2; A282 1, B282; B282, A282 2; B282, B282])
let () = M282_1.(go [B282; A282; C282] (function B282 -> 0 | A282 -> 1 | C282 -> 2) [B282, B282; B282, A282; B282, C282; A282, B282; A282, A282; A282, C282; C282, B282; C282, A282; C282, C282])
let () = print_newline ()

module M283_0 = struct type t = A283 of int | B283 end
module M283_1 = struct type t = B283 | A283 | C283 of int end
let () = M283_0.(go [A283 5; B283] (function A283 n -> n + 0 | B283 -> 1) [A283 1, A283 2; A283 1, B283; B283, A283 2; B283, B283])
let () = M283_1.(go [B283; A283; C283 5] (function B283 -> 0 | A283 -> 1 | C283 n -> n + 2) [B283, B283; B283, A283; B283, C283 2; A283, B283; A283, A283; A283, C283 2; C283 1, B283; C283 1, A283; C283 1, C283 2])
let () = print_newline ()

module M284_0 = struct type t = A284 of int | B284 end
module M284_1 = struct type t = B284 | A284 of int | C284 end
let () = M284_0.(go [A284 5; B284] (function A284 n -> n + 0 | B284 -> 1) [A284 1, A284 2; A284 1, B284; B284, A284 2; B284, B284])
let () = M284_1.(go [B284; A284 5; C284] (function B284 -> 0 | A284 n -> n + 1 | C284 -> 2) [B284, B284; B284, A284 2; B284, C284; A284 1, B284; A284 1, A284 2; A284 1, C284; C284, B284; C284, A284 2; C284, C284])
let () = print_newline ()

module M285_0 = struct type t = A285 of int | B285 end
module M285_1 = struct type t = B285 | A285 of int | C285 of int end
let () = M285_0.(go [A285 5; B285] (function A285 n -> n + 0 | B285 -> 1) [A285 1, A285 2; A285 1, B285; B285, A285 2; B285, B285])
let () = M285_1.(go [B285; A285 5; C285 5] (function B285 -> 0 | A285 n -> n + 1 | C285 n -> n + 2) [B285, B285; B285, A285 2; B285, C285 2; A285 1, B285; A285 1, A285 2; A285 1, C285 2; C285 1, B285; C285 1, A285 2; C285 1, C285 2])
let () = print_newline ()

module M286_0 = struct type t = A286 of int | B286 end
module M286_1 = struct type t = B286 of int | A286 | C286 end
let () = M286_0.(go [A286 5; B286] (function A286 n -> n + 0 | B286 -> 1) [A286 1, A286 2; A286 1, B286; B286, A286 2; B286, B286])
let () = M286_1.(go [B286 5; A286; C286] (function B286 n -> n + 0 | A286 -> 1 | C286 -> 2) [B286 1, B286 2; B286 1, A286; B286 1, C286; A286, B286 2; A286, A286; A286, C286; C286, B286 2; C286, A286; C286, C286])
let () = print_newline ()

module M287_0 = struct type t = A287 of int | B287 end
module M287_1 = struct type t = B287 of int | A287 | C287 of int end
let () = M287_0.(go [A287 5; B287] (function A287 n -> n + 0 | B287 -> 1) [A287 1, A287 2; A287 1, B287; B287, A287 2; B287, B287])
let () = M287_1.(go [B287 5; A287; C287 5] (function B287 n -> n + 0 | A287 -> 1 | C287 n -> n + 2) [B287 1, B287 2; B287 1, A287; B287 1, C287 2; A287, B287 2; A287, A287; A287, C287 2; C287 1, B287 2; C287 1, A287; C287 1, C287 2])
let () = print_newline ()

module M288_0 = struct type t = A288 of int | B288 end
module M288_1 = struct type t = B288 of int | A288 of int | C288 end
let () = M288_0.(go [A288 5; B288] (function A288 n -> n + 0 | B288 -> 1) [A288 1, A288 2; A288 1, B288; B288, A288 2; B288, B288])
let () = M288_1.(go [B288 5; A288 5; C288] (function B288 n -> n + 0 | A288 n -> n + 1 | C288 -> 2) [B288 1, B288 2; B288 1, A288 2; B288 1, C288; A288 1, B288 2; A288 1, A288 2; A288 1, C288; C288, B288 2; C288, A288 2; C288, C288])
let () = print_newline ()

module M289_0 = struct type t = A289 of int | B289 end
module M289_1 = struct type t = B289 of int | A289 of int | C289 of int end
let () = M289_0.(go [A289 5; B289] (function A289 n -> n + 0 | B289 -> 1) [A289 1, A289 2; A289 1, B289; B289, A289 2; B289, B289])
let () = M289_1.(go [B289 5; A289 5; C289 5] (function B289 n -> n + 0 | A289 n -> n + 1 | C289 n -> n + 2) [B289 1, B289 2; B289 1, A289 2; B289 1, C289 2; A289 1, B289 2; A289 1, A289 2; A289 1, C289 2; C289 1, B289 2; C289 1, A289 2; C289 1, C289 2])
let () = print_newline ()

module M290_0 = struct type t = A290 of int | B290 end
module M290_1 = struct type t = B290 | C290 | A290 end
let () = M290_0.(go [A290 5; B290] (function A290 n -> n + 0 | B290 -> 1) [A290 1, A290 2; A290 1, B290; B290, A290 2; B290, B290])
let () = M290_1.(go [B290; C290; A290] (function B290 -> 0 | C290 -> 1 | A290 -> 2) [B290, B290; B290, C290; B290, A290; C290, B290; C290, C290; C290, A290; A290, B290; A290, C290; A290, A290])
let () = print_newline ()

module M291_0 = struct type t = A291 of int | B291 end
module M291_1 = struct type t = B291 | C291 | A291 of int end
let () = M291_0.(go [A291 5; B291] (function A291 n -> n + 0 | B291 -> 1) [A291 1, A291 2; A291 1, B291; B291, A291 2; B291, B291])
let () = M291_1.(go [B291; C291; A291 5] (function B291 -> 0 | C291 -> 1 | A291 n -> n + 2) [B291, B291; B291, C291; B291, A291 2; C291, B291; C291, C291; C291, A291 2; A291 1, B291; A291 1, C291; A291 1, A291 2])
let () = print_newline ()

module M292_0 = struct type t = A292 of int | B292 end
module M292_1 = struct type t = B292 | C292 of int | A292 end
let () = M292_0.(go [A292 5; B292] (function A292 n -> n + 0 | B292 -> 1) [A292 1, A292 2; A292 1, B292; B292, A292 2; B292, B292])
let () = M292_1.(go [B292; C292 5; A292] (function B292 -> 0 | C292 n -> n + 1 | A292 -> 2) [B292, B292; B292, C292 2; B292, A292; C292 1, B292; C292 1, C292 2; C292 1, A292; A292, B292; A292, C292 2; A292, A292])
let () = print_newline ()

module M293_0 = struct type t = A293 of int | B293 end
module M293_1 = struct type t = B293 | C293 of int | A293 of int end
let () = M293_0.(go [A293 5; B293] (function A293 n -> n + 0 | B293 -> 1) [A293 1, A293 2; A293 1, B293; B293, A293 2; B293, B293])
let () = M293_1.(go [B293; C293 5; A293 5] (function B293 -> 0 | C293 n -> n + 1 | A293 n -> n + 2) [B293, B293; B293, C293 2; B293, A293 2; C293 1, B293; C293 1, C293 2; C293 1, A293 2; A293 1, B293; A293 1, C293 2; A293 1, A293 2])
let () = print_newline ()

module M294_0 = struct type t = A294 of int | B294 end
module M294_1 = struct type t = B294 of int | C294 | A294 end
let () = M294_0.(go [A294 5; B294] (function A294 n -> n + 0 | B294 -> 1) [A294 1, A294 2; A294 1, B294; B294, A294 2; B294, B294])
let () = M294_1.(go [B294 5; C294; A294] (function B294 n -> n + 0 | C294 -> 1 | A294 -> 2) [B294 1, B294 2; B294 1, C294; B294 1, A294; C294, B294 2; C294, C294; C294, A294; A294, B294 2; A294, C294; A294, A294])
let () = print_newline ()

module M295_0 = struct type t = A295 of int | B295 end
module M295_1 = struct type t = B295 of int | C295 | A295 of int end
let () = M295_0.(go [A295 5; B295] (function A295 n -> n + 0 | B295 -> 1) [A295 1, A295 2; A295 1, B295; B295, A295 2; B295, B295])
let () = M295_1.(go [B295 5; C295; A295 5] (function B295 n -> n + 0 | C295 -> 1 | A295 n -> n + 2) [B295 1, B295 2; B295 1, C295; B295 1, A295 2; C295, B295 2; C295, C295; C295, A295 2; A295 1, B295 2; A295 1, C295; A295 1, A295 2])
let () = print_newline ()

module M296_0 = struct type t = A296 of int | B296 end
module M296_1 = struct type t = B296 of int | C296 of int | A296 end
let () = M296_0.(go [A296 5; B296] (function A296 n -> n + 0 | B296 -> 1) [A296 1, A296 2; A296 1, B296; B296, A296 2; B296, B296])
let () = M296_1.(go [B296 5; C296 5; A296] (function B296 n -> n + 0 | C296 n -> n + 1 | A296 -> 2) [B296 1, B296 2; B296 1, C296 2; B296 1, A296; C296 1, B296 2; C296 1, C296 2; C296 1, A296; A296, B296 2; A296, C296 2; A296, A296])
let () = print_newline ()

module M297_0 = struct type t = A297 of int | B297 end
module M297_1 = struct type t = B297 of int | C297 of int | A297 of int end
let () = M297_0.(go [A297 5; B297] (function A297 n -> n + 0 | B297 -> 1) [A297 1, A297 2; A297 1, B297; B297, A297 2; B297, B297])
let () = M297_1.(go [B297 5; C297 5; A297 5] (function B297 n -> n + 0 | C297 n -> n + 1 | A297 n -> n + 2) [B297 1, B297 2; B297 1, C297 2; B297 1, A297 2; C297 1, B297 2; C297 1, C297 2; C297 1, A297 2; A297 1, B297 2; A297 1, C297 2; A297 1, A297 2])
let () = print_newline ()

module M298_0 = struct type t = A298 of int | B298 end
module M298_1 = struct type t = C298 | A298 | B298 end
let () = M298_0.(go [A298 5; B298] (function A298 n -> n + 0 | B298 -> 1) [A298 1, A298 2; A298 1, B298; B298, A298 2; B298, B298])
let () = M298_1.(go [C298; A298; B298] (function C298 -> 0 | A298 -> 1 | B298 -> 2) [C298, C298; C298, A298; C298, B298; A298, C298; A298, A298; A298, B298; B298, C298; B298, A298; B298, B298])
let () = print_newline ()

module M299_0 = struct type t = A299 of int | B299 end
module M299_1 = struct type t = C299 | A299 | B299 of int end
let () = M299_0.(go [A299 5; B299] (function A299 n -> n + 0 | B299 -> 1) [A299 1, A299 2; A299 1, B299; B299, A299 2; B299, B299])
let () = M299_1.(go [C299; A299; B299 5] (function C299 -> 0 | A299 -> 1 | B299 n -> n + 2) [C299, C299; C299, A299; C299, B299 2; A299, C299; A299, A299; A299, B299 2; B299 1, C299; B299 1, A299; B299 1, B299 2])
let () = print_newline ()

module M300_0 = struct type t = A300 of int | B300 end
module M300_1 = struct type t = C300 | A300 of int | B300 end
let () = M300_0.(go [A300 5; B300] (function A300 n -> n + 0 | B300 -> 1) [A300 1, A300 2; A300 1, B300; B300, A300 2; B300, B300])
let () = M300_1.(go [C300; A300 5; B300] (function C300 -> 0 | A300 n -> n + 1 | B300 -> 2) [C300, C300; C300, A300 2; C300, B300; A300 1, C300; A300 1, A300 2; A300 1, B300; B300, C300; B300, A300 2; B300, B300])
let () = print_newline ()

module M301_0 = struct type t = A301 of int | B301 end
module M301_1 = struct type t = C301 | A301 of int | B301 of int end
let () = M301_0.(go [A301 5; B301] (function A301 n -> n + 0 | B301 -> 1) [A301 1, A301 2; A301 1, B301; B301, A301 2; B301, B301])
let () = M301_1.(go [C301; A301 5; B301 5] (function C301 -> 0 | A301 n -> n + 1 | B301 n -> n + 2) [C301, C301; C301, A301 2; C301, B301 2; A301 1, C301; A301 1, A301 2; A301 1, B301 2; B301 1, C301; B301 1, A301 2; B301 1, B301 2])
let () = print_newline ()

module M302_0 = struct type t = A302 of int | B302 end
module M302_1 = struct type t = C302 of int | A302 | B302 end
let () = M302_0.(go [A302 5; B302] (function A302 n -> n + 0 | B302 -> 1) [A302 1, A302 2; A302 1, B302; B302, A302 2; B302, B302])
let () = M302_1.(go [C302 5; A302; B302] (function C302 n -> n + 0 | A302 -> 1 | B302 -> 2) [C302 1, C302 2; C302 1, A302; C302 1, B302; A302, C302 2; A302, A302; A302, B302; B302, C302 2; B302, A302; B302, B302])
let () = print_newline ()

module M303_0 = struct type t = A303 of int | B303 end
module M303_1 = struct type t = C303 of int | A303 | B303 of int end
let () = M303_0.(go [A303 5; B303] (function A303 n -> n + 0 | B303 -> 1) [A303 1, A303 2; A303 1, B303; B303, A303 2; B303, B303])
let () = M303_1.(go [C303 5; A303; B303 5] (function C303 n -> n + 0 | A303 -> 1 | B303 n -> n + 2) [C303 1, C303 2; C303 1, A303; C303 1, B303 2; A303, C303 2; A303, A303; A303, B303 2; B303 1, C303 2; B303 1, A303; B303 1, B303 2])
let () = print_newline ()

module M304_0 = struct type t = A304 of int | B304 end
module M304_1 = struct type t = C304 of int | A304 of int | B304 end
let () = M304_0.(go [A304 5; B304] (function A304 n -> n + 0 | B304 -> 1) [A304 1, A304 2; A304 1, B304; B304, A304 2; B304, B304])
let () = M304_1.(go [C304 5; A304 5; B304] (function C304 n -> n + 0 | A304 n -> n + 1 | B304 -> 2) [C304 1, C304 2; C304 1, A304 2; C304 1, B304; A304 1, C304 2; A304 1, A304 2; A304 1, B304; B304, C304 2; B304, A304 2; B304, B304])
let () = print_newline ()

module M305_0 = struct type t = A305 of int | B305 end
module M305_1 = struct type t = C305 of int | A305 of int | B305 of int end
let () = M305_0.(go [A305 5; B305] (function A305 n -> n + 0 | B305 -> 1) [A305 1, A305 2; A305 1, B305; B305, A305 2; B305, B305])
let () = M305_1.(go [C305 5; A305 5; B305 5] (function C305 n -> n + 0 | A305 n -> n + 1 | B305 n -> n + 2) [C305 1, C305 2; C305 1, A305 2; C305 1, B305 2; A305 1, C305 2; A305 1, A305 2; A305 1, B305 2; B305 1, C305 2; B305 1, A305 2; B305 1, B305 2])
let () = print_newline ()

module M306_0 = struct type t = A306 of int | B306 end
module M306_1 = struct type t = C306 | B306 | A306 end
let () = M306_0.(go [A306 5; B306] (function A306 n -> n + 0 | B306 -> 1) [A306 1, A306 2; A306 1, B306; B306, A306 2; B306, B306])
let () = M306_1.(go [C306; B306; A306] (function C306 -> 0 | B306 -> 1 | A306 -> 2) [C306, C306; C306, B306; C306, A306; B306, C306; B306, B306; B306, A306; A306, C306; A306, B306; A306, A306])
let () = print_newline ()

module M307_0 = struct type t = A307 of int | B307 end
module M307_1 = struct type t = C307 | B307 | A307 of int end
let () = M307_0.(go [A307 5; B307] (function A307 n -> n + 0 | B307 -> 1) [A307 1, A307 2; A307 1, B307; B307, A307 2; B307, B307])
let () = M307_1.(go [C307; B307; A307 5] (function C307 -> 0 | B307 -> 1 | A307 n -> n + 2) [C307, C307; C307, B307; C307, A307 2; B307, C307; B307, B307; B307, A307 2; A307 1, C307; A307 1, B307; A307 1, A307 2])
let () = print_newline ()

module M308_0 = struct type t = A308 of int | B308 end
module M308_1 = struct type t = C308 | B308 of int | A308 end
let () = M308_0.(go [A308 5; B308] (function A308 n -> n + 0 | B308 -> 1) [A308 1, A308 2; A308 1, B308; B308, A308 2; B308, B308])
let () = M308_1.(go [C308; B308 5; A308] (function C308 -> 0 | B308 n -> n + 1 | A308 -> 2) [C308, C308; C308, B308 2; C308, A308; B308 1, C308; B308 1, B308 2; B308 1, A308; A308, C308; A308, B308 2; A308, A308])
let () = print_newline ()

module M309_0 = struct type t = A309 of int | B309 end
module M309_1 = struct type t = C309 | B309 of int | A309 of int end
let () = M309_0.(go [A309 5; B309] (function A309 n -> n + 0 | B309 -> 1) [A309 1, A309 2; A309 1, B309; B309, A309 2; B309, B309])
let () = M309_1.(go [C309; B309 5; A309 5] (function C309 -> 0 | B309 n -> n + 1 | A309 n -> n + 2) [C309, C309; C309, B309 2; C309, A309 2; B309 1, C309; B309 1, B309 2; B309 1, A309 2; A309 1, C309; A309 1, B309 2; A309 1, A309 2])
let () = print_newline ()

module M310_0 = struct type t = A310 of int | B310 end
module M310_1 = struct type t = C310 of int | B310 | A310 end
let () = M310_0.(go [A310 5; B310] (function A310 n -> n + 0 | B310 -> 1) [A310 1, A310 2; A310 1, B310; B310, A310 2; B310, B310])
let () = M310_1.(go [C310 5; B310; A310] (function C310 n -> n + 0 | B310 -> 1 | A310 -> 2) [C310 1, C310 2; C310 1, B310; C310 1, A310; B310, C310 2; B310, B310; B310, A310; A310, C310 2; A310, B310; A310, A310])
let () = print_newline ()

module M311_0 = struct type t = A311 of int | B311 end
module M311_1 = struct type t = C311 of int | B311 | A311 of int end
let () = M311_0.(go [A311 5; B311] (function A311 n -> n + 0 | B311 -> 1) [A311 1, A311 2; A311 1, B311; B311, A311 2; B311, B311])
let () = M311_1.(go [C311 5; B311; A311 5] (function C311 n -> n + 0 | B311 -> 1 | A311 n -> n + 2) [C311 1, C311 2; C311 1, B311; C311 1, A311 2; B311, C311 2; B311, B311; B311, A311 2; A311 1, C311 2; A311 1, B311; A311 1, A311 2])
let () = print_newline ()

module M312_0 = struct type t = A312 of int | B312 end
module M312_1 = struct type t = C312 of int | B312 of int | A312 end
let () = M312_0.(go [A312 5; B312] (function A312 n -> n + 0 | B312 -> 1) [A312 1, A312 2; A312 1, B312; B312, A312 2; B312, B312])
let () = M312_1.(go [C312 5; B312 5; A312] (function C312 n -> n + 0 | B312 n -> n + 1 | A312 -> 2) [C312 1, C312 2; C312 1, B312 2; C312 1, A312; B312 1, C312 2; B312 1, B312 2; B312 1, A312; A312, C312 2; A312, B312 2; A312, A312])
let () = print_newline ()

module M313_0 = struct type t = A313 of int | B313 end
module M313_1 = struct type t = C313 of int | B313 of int | A313 of int end
let () = M313_0.(go [A313 5; B313] (function A313 n -> n + 0 | B313 -> 1) [A313 1, A313 2; A313 1, B313; B313, A313 2; B313, B313])
let () = M313_1.(go [C313 5; B313 5; A313 5] (function C313 n -> n + 0 | B313 n -> n + 1 | A313 n -> n + 2) [C313 1, C313 2; C313 1, B313 2; C313 1, A313 2; B313 1, C313 2; B313 1, B313 2; B313 1, A313 2; A313 1, C313 2; A313 1, B313 2; A313 1, A313 2])
let () = print_newline ()

module M314_0 = struct type t = A314 of int | B314 of int end
module M314_1 = struct type t = A314 end
let () = M314_0.(go [A314 5; B314 5] (function A314 n -> n + 0 | B314 n -> n + 1) [A314 1, A314 2; A314 1, B314 2; B314 1, A314 2; B314 1, B314 2])
let () = M314_1.(go [A314] (function A314 -> 0) [A314, A314])
let () = print_newline ()

module M315_0 = struct type t = A315 of int | B315 of int end
module M315_1 = struct type t = A315 of int end
let () = M315_0.(go [A315 5; B315 5] (function A315 n -> n + 0 | B315 n -> n + 1) [A315 1, A315 2; A315 1, B315 2; B315 1, A315 2; B315 1, B315 2])
let () = M315_1.(go [A315 5] (function A315 n -> n + 0) [A315 1, A315 2])
let () = print_newline ()

module M316_0 = struct type t = A316 of int | B316 of int end
module M316_1 = struct type t = B316 end
let () = M316_0.(go [A316 5; B316 5] (function A316 n -> n + 0 | B316 n -> n + 1) [A316 1, A316 2; A316 1, B316 2; B316 1, A316 2; B316 1, B316 2])
let () = M316_1.(go [B316] (function B316 -> 0) [B316, B316])
let () = print_newline ()

module M317_0 = struct type t = A317 of int | B317 of int end
module M317_1 = struct type t = B317 of int end
let () = M317_0.(go [A317 5; B317 5] (function A317 n -> n + 0 | B317 n -> n + 1) [A317 1, A317 2; A317 1, B317 2; B317 1, A317 2; B317 1, B317 2])
let () = M317_1.(go [B317 5] (function B317 n -> n + 0) [B317 1, B317 2])
let () = print_newline ()

module M318_0 = struct type t = A318 of int | B318 of int end
module M318_1 = struct type t = C318 end
let () = M318_0.(go [A318 5; B318 5] (function A318 n -> n + 0 | B318 n -> n + 1) [A318 1, A318 2; A318 1, B318 2; B318 1, A318 2; B318 1, B318 2])
let () = M318_1.(go [C318] (function C318 -> 0) [C318, C318])
let () = print_newline ()

module M319_0 = struct type t = A319 of int | B319 of int end
module M319_1 = struct type t = C319 of int end
let () = M319_0.(go [A319 5; B319 5] (function A319 n -> n + 0 | B319 n -> n + 1) [A319 1, A319 2; A319 1, B319 2; B319 1, A319 2; B319 1, B319 2])
let () = M319_1.(go [C319 5] (function C319 n -> n + 0) [C319 1, C319 2])
let () = print_newline ()

module M320_0 = struct type t = A320 of int | B320 of int end
module M320_1 = struct type t = A320 | B320 end
let () = M320_0.(go [A320 5; B320 5] (function A320 n -> n + 0 | B320 n -> n + 1) [A320 1, A320 2; A320 1, B320 2; B320 1, A320 2; B320 1, B320 2])
let () = M320_1.(go [A320; B320] (function A320 -> 0 | B320 -> 1) [A320, A320; A320, B320; B320, A320; B320, B320])
let () = print_newline ()

module M321_0 = struct type t = A321 of int | B321 of int end
module M321_1 = struct type t = A321 | B321 of int end
let () = M321_0.(go [A321 5; B321 5] (function A321 n -> n + 0 | B321 n -> n + 1) [A321 1, A321 2; A321 1, B321 2; B321 1, A321 2; B321 1, B321 2])
let () = M321_1.(go [A321; B321 5] (function A321 -> 0 | B321 n -> n + 1) [A321, A321; A321, B321 2; B321 1, A321; B321 1, B321 2])
let () = print_newline ()

module M322_0 = struct type t = A322 of int | B322 of int end
module M322_1 = struct type t = A322 of int | B322 end
let () = M322_0.(go [A322 5; B322 5] (function A322 n -> n + 0 | B322 n -> n + 1) [A322 1, A322 2; A322 1, B322 2; B322 1, A322 2; B322 1, B322 2])
let () = M322_1.(go [A322 5; B322] (function A322 n -> n + 0 | B322 -> 1) [A322 1, A322 2; A322 1, B322; B322, A322 2; B322, B322])
let () = print_newline ()

module M323_0 = struct type t = A323 of int | B323 of int end
module M323_1 = struct type t = A323 of int | B323 of int end
let () = M323_0.(go [A323 5; B323 5] (function A323 n -> n + 0 | B323 n -> n + 1) [A323 1, A323 2; A323 1, B323 2; B323 1, A323 2; B323 1, B323 2])
let () = M323_1.(go [A323 5; B323 5] (function A323 n -> n + 0 | B323 n -> n + 1) [A323 1, A323 2; A323 1, B323 2; B323 1, A323 2; B323 1, B323 2])
let () = print_newline ()

module M324_0 = struct type t = A324 of int | B324 of int end
module M324_1 = struct type t = A324 | C324 end
let () = M324_0.(go [A324 5; B324 5] (function A324 n -> n + 0 | B324 n -> n + 1) [A324 1, A324 2; A324 1, B324 2; B324 1, A324 2; B324 1, B324 2])
let () = M324_1.(go [A324; C324] (function A324 -> 0 | C324 -> 1) [A324, A324; A324, C324; C324, A324; C324, C324])
let () = print_newline ()

module M325_0 = struct type t = A325 of int | B325 of int end
module M325_1 = struct type t = A325 | C325 of int end
let () = M325_0.(go [A325 5; B325 5] (function A325 n -> n + 0 | B325 n -> n + 1) [A325 1, A325 2; A325 1, B325 2; B325 1, A325 2; B325 1, B325 2])
let () = M325_1.(go [A325; C325 5] (function A325 -> 0 | C325 n -> n + 1) [A325, A325; A325, C325 2; C325 1, A325; C325 1, C325 2])
let () = print_newline ()

module M326_0 = struct type t = A326 of int | B326 of int end
module M326_1 = struct type t = A326 of int | C326 end
let () = M326_0.(go [A326 5; B326 5] (function A326 n -> n + 0 | B326 n -> n + 1) [A326 1, A326 2; A326 1, B326 2; B326 1, A326 2; B326 1, B326 2])
let () = M326_1.(go [A326 5; C326] (function A326 n -> n + 0 | C326 -> 1) [A326 1, A326 2; A326 1, C326; C326, A326 2; C326, C326])
let () = print_newline ()

module M327_0 = struct type t = A327 of int | B327 of int end
module M327_1 = struct type t = A327 of int | C327 of int end
let () = M327_0.(go [A327 5; B327 5] (function A327 n -> n + 0 | B327 n -> n + 1) [A327 1, A327 2; A327 1, B327 2; B327 1, A327 2; B327 1, B327 2])
let () = M327_1.(go [A327 5; C327 5] (function A327 n -> n + 0 | C327 n -> n + 1) [A327 1, A327 2; A327 1, C327 2; C327 1, A327 2; C327 1, C327 2])
let () = print_newline ()

module M328_0 = struct type t = A328 of int | B328 of int end
module M328_1 = struct type t = B328 | A328 end
let () = M328_0.(go [A328 5; B328 5] (function A328 n -> n + 0 | B328 n -> n + 1) [A328 1, A328 2; A328 1, B328 2; B328 1, A328 2; B328 1, B328 2])
let () = M328_1.(go [B328; A328] (function B328 -> 0 | A328 -> 1) [B328, B328; B328, A328; A328, B328; A328, A328])
let () = print_newline ()

module M329_0 = struct type t = A329 of int | B329 of int end
module M329_1 = struct type t = B329 | A329 of int end
let () = M329_0.(go [A329 5; B329 5] (function A329 n -> n + 0 | B329 n -> n + 1) [A329 1, A329 2; A329 1, B329 2; B329 1, A329 2; B329 1, B329 2])
let () = M329_1.(go [B329; A329 5] (function B329 -> 0 | A329 n -> n + 1) [B329, B329; B329, A329 2; A329 1, B329; A329 1, A329 2])
let () = print_newline ()

module M330_0 = struct type t = A330 of int | B330 of int end
module M330_1 = struct type t = B330 of int | A330 end
let () = M330_0.(go [A330 5; B330 5] (function A330 n -> n + 0 | B330 n -> n + 1) [A330 1, A330 2; A330 1, B330 2; B330 1, A330 2; B330 1, B330 2])
let () = M330_1.(go [B330 5; A330] (function B330 n -> n + 0 | A330 -> 1) [B330 1, B330 2; B330 1, A330; A330, B330 2; A330, A330])
let () = print_newline ()

module M331_0 = struct type t = A331 of int | B331 of int end
module M331_1 = struct type t = B331 of int | A331 of int end
let () = M331_0.(go [A331 5; B331 5] (function A331 n -> n + 0 | B331 n -> n + 1) [A331 1, A331 2; B331 1, B331 2])
let () = M331_1.(go [B331 5; A331 5] (function B331 n -> n + 0 | A331 n -> n + 1) [B331 1, B331 2; A331 1, A331 2])
let () = print_newline ()

module M332_0 = struct type t = A332 of int | B332 of int end
module M332_1 = struct type t = B332 | C332 end
let () = M332_0.(go [A332 5; B332 5] (function A332 n -> n + 0 | B332 n -> n + 1) [A332 1, A332 2; A332 1, B332 2; B332 1, A332 2; B332 1, B332 2])
let () = M332_1.(go [B332; C332] (function B332 -> 0 | C332 -> 1) [B332, B332; B332, C332; C332, B332; C332, C332])
let () = print_newline ()

module M333_0 = struct type t = A333 of int | B333 of int end
module M333_1 = struct type t = B333 | C333 of int end
let () = M333_0.(go [A333 5; B333 5] (function A333 n -> n + 0 | B333 n -> n + 1) [A333 1, A333 2; A333 1, B333 2; B333 1, A333 2; B333 1, B333 2])
let () = M333_1.(go [B333; C333 5] (function B333 -> 0 | C333 n -> n + 1) [B333, B333; B333, C333 2; C333 1, B333; C333 1, C333 2])
let () = print_newline ()

module M334_0 = struct type t = A334 of int | B334 of int end
module M334_1 = struct type t = B334 of int | C334 end
let () = M334_0.(go [A334 5; B334 5] (function A334 n -> n + 0 | B334 n -> n + 1) [A334 1, A334 2; A334 1, B334 2; B334 1, A334 2; B334 1, B334 2])
let () = M334_1.(go [B334 5; C334] (function B334 n -> n + 0 | C334 -> 1) [B334 1, B334 2; B334 1, C334; C334, B334 2; C334, C334])
let () = print_newline ()

module M335_0 = struct type t = A335 of int | B335 of int end
module M335_1 = struct type t = B335 of int | C335 of int end
let () = M335_0.(go [A335 5; B335 5] (function A335 n -> n + 0 | B335 n -> n + 1) [A335 1, A335 2; A335 1, B335 2; B335 1, A335 2; B335 1, B335 2])
let () = M335_1.(go [B335 5; C335 5] (function B335 n -> n + 0 | C335 n -> n + 1) [B335 1, B335 2; B335 1, C335 2; C335 1, B335 2; C335 1, C335 2])
let () = print_newline ()

module M336_0 = struct type t = A336 of int | B336 of int end
module M336_1 = struct type t = C336 | A336 end
let () = M336_0.(go [A336 5; B336 5] (function A336 n -> n + 0 | B336 n -> n + 1) [A336 1, A336 2; A336 1, B336 2; B336 1, A336 2; B336 1, B336 2])
let () = M336_1.(go [C336; A336] (function C336 -> 0 | A336 -> 1) [C336, C336; C336, A336; A336, C336; A336, A336])
let () = print_newline ()

module M337_0 = struct type t = A337 of int | B337 of int end
module M337_1 = struct type t = C337 | A337 of int end
let () = M337_0.(go [A337 5; B337 5] (function A337 n -> n + 0 | B337 n -> n + 1) [A337 1, A337 2; A337 1, B337 2; B337 1, A337 2; B337 1, B337 2])
let () = M337_1.(go [C337; A337 5] (function C337 -> 0 | A337 n -> n + 1) [C337, C337; C337, A337 2; A337 1, C337; A337 1, A337 2])
let () = print_newline ()

module M338_0 = struct type t = A338 of int | B338 of int end
module M338_1 = struct type t = C338 of int | A338 end
let () = M338_0.(go [A338 5; B338 5] (function A338 n -> n + 0 | B338 n -> n + 1) [A338 1, A338 2; A338 1, B338 2; B338 1, A338 2; B338 1, B338 2])
let () = M338_1.(go [C338 5; A338] (function C338 n -> n + 0 | A338 -> 1) [C338 1, C338 2; C338 1, A338; A338, C338 2; A338, A338])
let () = print_newline ()

module M339_0 = struct type t = A339 of int | B339 of int end
module M339_1 = struct type t = C339 of int | A339 of int end
let () = M339_0.(go [A339 5; B339 5] (function A339 n -> n + 0 | B339 n -> n + 1) [A339 1, A339 2; A339 1, B339 2; B339 1, A339 2; B339 1, B339 2])
let () = M339_1.(go [C339 5; A339 5] (function C339 n -> n + 0 | A339 n -> n + 1) [C339 1, C339 2; C339 1, A339 2; A339 1, C339 2; A339 1, A339 2])
let () = print_newline ()

module M340_0 = struct type t = A340 of int | B340 of int end
module M340_1 = struct type t = C340 | B340 end
let () = M340_0.(go [A340 5; B340 5] (function A340 n -> n + 0 | B340 n -> n + 1) [A340 1, A340 2; A340 1, B340 2; B340 1, A340 2; B340 1, B340 2])
let () = M340_1.(go [C340; B340] (function C340 -> 0 | B340 -> 1) [C340, C340; C340, B340; B340, C340; B340, B340])
let () = print_newline ()

module M341_0 = struct type t = A341 of int | B341 of int end
module M341_1 = struct type t = C341 | B341 of int end
let () = M341_0.(go [A341 5; B341 5] (function A341 n -> n + 0 | B341 n -> n + 1) [A341 1, A341 2; A341 1, B341 2; B341 1, A341 2; B341 1, B341 2])
let () = M341_1.(go [C341; B341 5] (function C341 -> 0 | B341 n -> n + 1) [C341, C341; C341, B341 2; B341 1, C341; B341 1, B341 2])
let () = print_newline ()

module M342_0 = struct type t = A342 of int | B342 of int end
module M342_1 = struct type t = C342 of int | B342 end
let () = M342_0.(go [A342 5; B342 5] (function A342 n -> n + 0 | B342 n -> n + 1) [A342 1, A342 2; A342 1, B342 2; B342 1, A342 2; B342 1, B342 2])
let () = M342_1.(go [C342 5; B342] (function C342 n -> n + 0 | B342 -> 1) [C342 1, C342 2; C342 1, B342; B342, C342 2; B342, B342])
let () = print_newline ()

module M343_0 = struct type t = A343 of int | B343 of int end
module M343_1 = struct type t = C343 of int | B343 of int end
let () = M343_0.(go [A343 5; B343 5] (function A343 n -> n + 0 | B343 n -> n + 1) [A343 1, A343 2; A343 1, B343 2; B343 1, A343 2; B343 1, B343 2])
let () = M343_1.(go [C343 5; B343 5] (function C343 n -> n + 0 | B343 n -> n + 1) [C343 1, C343 2; C343 1, B343 2; B343 1, C343 2; B343 1, B343 2])
let () = print_newline ()

module M344_0 = struct type t = A344 of int | B344 of int end
module M344_1 = struct type t = A344 | B344 | C344 end
let () = M344_0.(go [A344 5; B344 5] (function A344 n -> n + 0 | B344 n -> n + 1) [A344 1, A344 2; A344 1, B344 2; B344 1, A344 2; B344 1, B344 2])
let () = M344_1.(go [A344; B344; C344] (function A344 -> 0 | B344 -> 1 | C344 -> 2) [A344, A344; A344, B344; A344, C344; B344, A344; B344, B344; B344, C344; C344, A344; C344, B344; C344, C344])
let () = print_newline ()

module M345_0 = struct type t = A345 of int | B345 of int end
module M345_1 = struct type t = A345 | B345 | C345 of int end
let () = M345_0.(go [A345 5; B345 5] (function A345 n -> n + 0 | B345 n -> n + 1) [A345 1, A345 2; A345 1, B345 2; B345 1, A345 2; B345 1, B345 2])
let () = M345_1.(go [A345; B345; C345 5] (function A345 -> 0 | B345 -> 1 | C345 n -> n + 2) [A345, A345; A345, B345; A345, C345 2; B345, A345; B345, B345; B345, C345 2; C345 1, A345; C345 1, B345; C345 1, C345 2])
let () = print_newline ()

module M346_0 = struct type t = A346 of int | B346 of int end
module M346_1 = struct type t = A346 | B346 of int | C346 end
let () = M346_0.(go [A346 5; B346 5] (function A346 n -> n + 0 | B346 n -> n + 1) [A346 1, A346 2; A346 1, B346 2; B346 1, A346 2; B346 1, B346 2])
let () = M346_1.(go [A346; B346 5; C346] (function A346 -> 0 | B346 n -> n + 1 | C346 -> 2) [A346, A346; A346, B346 2; A346, C346; B346 1, A346; B346 1, B346 2; B346 1, C346; C346, A346; C346, B346 2; C346, C346])
let () = print_newline ()

module M347_0 = struct type t = A347 of int | B347 of int end
module M347_1 = struct type t = A347 | B347 of int | C347 of int end
let () = M347_0.(go [A347 5; B347 5] (function A347 n -> n + 0 | B347 n -> n + 1) [A347 1, A347 2; A347 1, B347 2; B347 1, A347 2; B347 1, B347 2])
let () = M347_1.(go [A347; B347 5; C347 5] (function A347 -> 0 | B347 n -> n + 1 | C347 n -> n + 2) [A347, A347; A347, B347 2; A347, C347 2; B347 1, A347; B347 1, B347 2; B347 1, C347 2; C347 1, A347; C347 1, B347 2; C347 1, C347 2])
let () = print_newline ()

module M348_0 = struct type t = A348 of int | B348 of int end
module M348_1 = struct type t = A348 of int | B348 | C348 end
let () = M348_0.(go [A348 5; B348 5] (function A348 n -> n + 0 | B348 n -> n + 1) [A348 1, A348 2; A348 1, B348 2; B348 1, A348 2; B348 1, B348 2])
let () = M348_1.(go [A348 5; B348; C348] (function A348 n -> n + 0 | B348 -> 1 | C348 -> 2) [A348 1, A348 2; A348 1, B348; A348 1, C348; B348, A348 2; B348, B348; B348, C348; C348, A348 2; C348, B348; C348, C348])
let () = print_newline ()

module M349_0 = struct type t = A349 of int | B349 of int end
module M349_1 = struct type t = A349 of int | B349 | C349 of int end
let () = M349_0.(go [A349 5; B349 5] (function A349 n -> n + 0 | B349 n -> n + 1) [A349 1, A349 2; A349 1, B349 2; B349 1, A349 2; B349 1, B349 2])
let () = M349_1.(go [A349 5; B349; C349 5] (function A349 n -> n + 0 | B349 -> 1 | C349 n -> n + 2) [A349 1, A349 2; A349 1, B349; A349 1, C349 2; B349, A349 2; B349, B349; B349, C349 2; C349 1, A349 2; C349 1, B349; C349 1, C349 2])
let () = print_newline ()

module M350_0 = struct type t = A350 of int | B350 of int end
module M350_1 = struct type t = A350 of int | B350 of int | C350 end
let () = M350_0.(go [A350 5; B350 5] (function A350 n -> n + 0 | B350 n -> n + 1) [A350 1, A350 2; A350 1, B350 2; B350 1, A350 2; B350 1, B350 2])
let () = M350_1.(go [A350 5; B350 5; C350] (function A350 n -> n + 0 | B350 n -> n + 1 | C350 -> 2) [A350 1, A350 2; A350 1, B350 2; A350 1, C350; B350 1, A350 2; B350 1, B350 2; B350 1, C350; C350, A350 2; C350, B350 2; C350, C350])
let () = print_newline ()

module M351_0 = struct type t = A351 of int | B351 of int end
module M351_1 = struct type t = A351 of int | B351 of int | C351 of int end
let () = M351_0.(go [A351 5; B351 5] (function A351 n -> n + 0 | B351 n -> n + 1) [A351 1, A351 2; A351 1, B351 2; B351 1, A351 2; B351 1, B351 2])
let () = M351_1.(go [A351 5; B351 5; C351 5] (function A351 n -> n + 0 | B351 n -> n + 1 | C351 n -> n + 2) [A351 1, A351 2; A351 1, B351 2; A351 1, C351 2; B351 1, A351 2; B351 1, B351 2; B351 1, C351 2; C351 1, A351 2; C351 1, B351 2; C351 1, C351 2])
let () = print_newline ()

module M352_0 = struct type t = A352 of int | B352 of int end
module M352_1 = struct type t = A352 | C352 | B352 end
let () = M352_0.(go [A352 5; B352 5] (function A352 n -> n + 0 | B352 n -> n + 1) [A352 1, A352 2; A352 1, B352 2; B352 1, A352 2; B352 1, B352 2])
let () = M352_1.(go [A352; C352; B352] (function A352 -> 0 | C352 -> 1 | B352 -> 2) [A352, A352; A352, C352; A352, B352; C352, A352; C352, C352; C352, B352; B352, A352; B352, C352; B352, B352])
let () = print_newline ()

module M353_0 = struct type t = A353 of int | B353 of int end
module M353_1 = struct type t = A353 | C353 | B353 of int end
let () = M353_0.(go [A353 5; B353 5] (function A353 n -> n + 0 | B353 n -> n + 1) [A353 1, A353 2; A353 1, B353 2; B353 1, A353 2; B353 1, B353 2])
let () = M353_1.(go [A353; C353; B353 5] (function A353 -> 0 | C353 -> 1 | B353 n -> n + 2) [A353, A353; A353, C353; A353, B353 2; C353, A353; C353, C353; C353, B353 2; B353 1, A353; B353 1, C353; B353 1, B353 2])
let () = print_newline ()

module M354_0 = struct type t = A354 of int | B354 of int end
module M354_1 = struct type t = A354 | C354 of int | B354 end
let () = M354_0.(go [A354 5; B354 5] (function A354 n -> n + 0 | B354 n -> n + 1) [A354 1, A354 2; A354 1, B354 2; B354 1, A354 2; B354 1, B354 2])
let () = M354_1.(go [A354; C354 5; B354] (function A354 -> 0 | C354 n -> n + 1 | B354 -> 2) [A354, A354; A354, C354 2; A354, B354; C354 1, A354; C354 1, C354 2; C354 1, B354; B354, A354; B354, C354 2; B354, B354])
let () = print_newline ()

module M355_0 = struct type t = A355 of int | B355 of int end
module M355_1 = struct type t = A355 | C355 of int | B355 of int end
let () = M355_0.(go [A355 5; B355 5] (function A355 n -> n + 0 | B355 n -> n + 1) [A355 1, A355 2; A355 1, B355 2; B355 1, A355 2; B355 1, B355 2])
let () = M355_1.(go [A355; C355 5; B355 5] (function A355 -> 0 | C355 n -> n + 1 | B355 n -> n + 2) [A355, A355; A355, C355 2; A355, B355 2; C355 1, A355; C355 1, C355 2; C355 1, B355 2; B355 1, A355; B355 1, C355 2; B355 1, B355 2])
let () = print_newline ()

module M356_0 = struct type t = A356 of int | B356 of int end
module M356_1 = struct type t = A356 of int | C356 | B356 end
let () = M356_0.(go [A356 5; B356 5] (function A356 n -> n + 0 | B356 n -> n + 1) [A356 1, A356 2; A356 1, B356 2; B356 1, A356 2; B356 1, B356 2])
let () = M356_1.(go [A356 5; C356; B356] (function A356 n -> n + 0 | C356 -> 1 | B356 -> 2) [A356 1, A356 2; A356 1, C356; A356 1, B356; C356, A356 2; C356, C356; C356, B356; B356, A356 2; B356, C356; B356, B356])
let () = print_newline ()

module M357_0 = struct type t = A357 of int | B357 of int end
module M357_1 = struct type t = A357 of int | C357 | B357 of int end
let () = M357_0.(go [A357 5; B357 5] (function A357 n -> n + 0 | B357 n -> n + 1) [A357 1, A357 2; A357 1, B357 2; B357 1, A357 2; B357 1, B357 2])
let () = M357_1.(go [A357 5; C357; B357 5] (function A357 n -> n + 0 | C357 -> 1 | B357 n -> n + 2) [A357 1, A357 2; A357 1, C357; A357 1, B357 2; C357, A357 2; C357, C357; C357, B357 2; B357 1, A357 2; B357 1, C357; B357 1, B357 2])
let () = print_newline ()

module M358_0 = struct type t = A358 of int | B358 of int end
module M358_1 = struct type t = A358 of int | C358 of int | B358 end
let () = M358_0.(go [A358 5; B358 5] (function A358 n -> n + 0 | B358 n -> n + 1) [A358 1, A358 2; A358 1, B358 2; B358 1, A358 2; B358 1, B358 2])
let () = M358_1.(go [A358 5; C358 5; B358] (function A358 n -> n + 0 | C358 n -> n + 1 | B358 -> 2) [A358 1, A358 2; A358 1, C358 2; A358 1, B358; C358 1, A358 2; C358 1, C358 2; C358 1, B358; B358, A358 2; B358, C358 2; B358, B358])
let () = print_newline ()

module M359_0 = struct type t = A359 of int | B359 of int end
module M359_1 = struct type t = A359 of int | C359 of int | B359 of int end
let () = M359_0.(go [A359 5; B359 5] (function A359 n -> n + 0 | B359 n -> n + 1) [A359 1, A359 2; A359 1, B359 2; B359 1, A359 2; B359 1, B359 2])
let () = M359_1.(go [A359 5; C359 5; B359 5] (function A359 n -> n + 0 | C359 n -> n + 1 | B359 n -> n + 2) [A359 1, A359 2; A359 1, C359 2; A359 1, B359 2; C359 1, A359 2; C359 1, C359 2; C359 1, B359 2; B359 1, A359 2; B359 1, C359 2; B359 1, B359 2])
let () = print_newline ()

module M360_0 = struct type t = A360 of int | B360 of int end
module M360_1 = struct type t = B360 | A360 | C360 end
let () = M360_0.(go [A360 5; B360 5] (function A360 n -> n + 0 | B360 n -> n + 1) [A360 1, A360 2; A360 1, B360 2; B360 1, A360 2; B360 1, B360 2])
let () = M360_1.(go [B360; A360; C360] (function B360 -> 0 | A360 -> 1 | C360 -> 2) [B360, B360; B360, A360; B360, C360; A360, B360; A360, A360; A360, C360; C360, B360; C360, A360; C360, C360])
let () = print_newline ()

module M361_0 = struct type t = A361 of int | B361 of int end
module M361_1 = struct type t = B361 | A361 | C361 of int end
let () = M361_0.(go [A361 5; B361 5] (function A361 n -> n + 0 | B361 n -> n + 1) [A361 1, A361 2; A361 1, B361 2; B361 1, A361 2; B361 1, B361 2])
let () = M361_1.(go [B361; A361; C361 5] (function B361 -> 0 | A361 -> 1 | C361 n -> n + 2) [B361, B361; B361, A361; B361, C361 2; A361, B361; A361, A361; A361, C361 2; C361 1, B361; C361 1, A361; C361 1, C361 2])
let () = print_newline ()

module M362_0 = struct type t = A362 of int | B362 of int end
module M362_1 = struct type t = B362 | A362 of int | C362 end
let () = M362_0.(go [A362 5; B362 5] (function A362 n -> n + 0 | B362 n -> n + 1) [A362 1, A362 2; A362 1, B362 2; B362 1, A362 2; B362 1, B362 2])
let () = M362_1.(go [B362; A362 5; C362] (function B362 -> 0 | A362 n -> n + 1 | C362 -> 2) [B362, B362; B362, A362 2; B362, C362; A362 1, B362; A362 1, A362 2; A362 1, C362; C362, B362; C362, A362 2; C362, C362])
let () = print_newline ()

module M363_0 = struct type t = A363 of int | B363 of int end
module M363_1 = struct type t = B363 | A363 of int | C363 of int end
let () = M363_0.(go [A363 5; B363 5] (function A363 n -> n + 0 | B363 n -> n + 1) [A363 1, A363 2; A363 1, B363 2; B363 1, A363 2; B363 1, B363 2])
let () = M363_1.(go [B363; A363 5; C363 5] (function B363 -> 0 | A363 n -> n + 1 | C363 n -> n + 2) [B363, B363; B363, A363 2; B363, C363 2; A363 1, B363; A363 1, A363 2; A363 1, C363 2; C363 1, B363; C363 1, A363 2; C363 1, C363 2])
let () = print_newline ()

module M364_0 = struct type t = A364 of int | B364 of int end
module M364_1 = struct type t = B364 of int | A364 | C364 end
let () = M364_0.(go [A364 5; B364 5] (function A364 n -> n + 0 | B364 n -> n + 1) [A364 1, A364 2; A364 1, B364 2; B364 1, A364 2; B364 1, B364 2])
let () = M364_1.(go [B364 5; A364; C364] (function B364 n -> n + 0 | A364 -> 1 | C364 -> 2) [B364 1, B364 2; B364 1, A364; B364 1, C364; A364, B364 2; A364, A364; A364, C364; C364, B364 2; C364, A364; C364, C364])
let () = print_newline ()

module M365_0 = struct type t = A365 of int | B365 of int end
module M365_1 = struct type t = B365 of int | A365 | C365 of int end
let () = M365_0.(go [A365 5; B365 5] (function A365 n -> n + 0 | B365 n -> n + 1) [A365 1, A365 2; A365 1, B365 2; B365 1, A365 2; B365 1, B365 2])
let () = M365_1.(go [B365 5; A365; C365 5] (function B365 n -> n + 0 | A365 -> 1 | C365 n -> n + 2) [B365 1, B365 2; B365 1, A365; B365 1, C365 2; A365, B365 2; A365, A365; A365, C365 2; C365 1, B365 2; C365 1, A365; C365 1, C365 2])
let () = print_newline ()

module M366_0 = struct type t = A366 of int | B366 of int end
module M366_1 = struct type t = B366 of int | A366 of int | C366 end
let () = M366_0.(go [A366 5; B366 5] (function A366 n -> n + 0 | B366 n -> n + 1) [A366 1, A366 2; B366 1, B366 2])
let () = M366_1.(go [B366 5; A366 5; C366] (function B366 n -> n + 0 | A366 n -> n + 1 | C366 -> 2) [B366 1, B366 2; B366 1, C366; A366 1, A366 2; A366 1, C366; C366, B366 2; C366, A366 2; C366, C366])
let () = print_newline ()

module M367_0 = struct type t = A367 of int | B367 of int end
module M367_1 = struct type t = B367 of int | A367 of int | C367 of int end
let () = M367_0.(go [A367 5; B367 5] (function A367 n -> n + 0 | B367 n -> n + 1) [A367 1, A367 2; B367 1, B367 2])
let () = M367_1.(go [B367 5; A367 5; C367 5] (function B367 n -> n + 0 | A367 n -> n + 1 | C367 n -> n + 2) [B367 1, B367 2; B367 1, C367 2; A367 1, A367 2; A367 1, C367 2; C367 1, B367 2; C367 1, A367 2; C367 1, C367 2])
let () = print_newline ()

module M368_0 = struct type t = A368 of int | B368 of int end
module M368_1 = struct type t = B368 | C368 | A368 end
let () = M368_0.(go [A368 5; B368 5] (function A368 n -> n + 0 | B368 n -> n + 1) [A368 1, A368 2; A368 1, B368 2; B368 1, A368 2; B368 1, B368 2])
let () = M368_1.(go [B368; C368; A368] (function B368 -> 0 | C368 -> 1 | A368 -> 2) [B368, B368; B368, C368; B368, A368; C368, B368; C368, C368; C368, A368; A368, B368; A368, C368; A368, A368])
let () = print_newline ()

module M369_0 = struct type t = A369 of int | B369 of int end
module M369_1 = struct type t = B369 | C369 | A369 of int end
let () = M369_0.(go [A369 5; B369 5] (function A369 n -> n + 0 | B369 n -> n + 1) [A369 1, A369 2; A369 1, B369 2; B369 1, A369 2; B369 1, B369 2])
let () = M369_1.(go [B369; C369; A369 5] (function B369 -> 0 | C369 -> 1 | A369 n -> n + 2) [B369, B369; B369, C369; B369, A369 2; C369, B369; C369, C369; C369, A369 2; A369 1, B369; A369 1, C369; A369 1, A369 2])
let () = print_newline ()

module M370_0 = struct type t = A370 of int | B370 of int end
module M370_1 = struct type t = B370 | C370 of int | A370 end
let () = M370_0.(go [A370 5; B370 5] (function A370 n -> n + 0 | B370 n -> n + 1) [A370 1, A370 2; A370 1, B370 2; B370 1, A370 2; B370 1, B370 2])
let () = M370_1.(go [B370; C370 5; A370] (function B370 -> 0 | C370 n -> n + 1 | A370 -> 2) [B370, B370; B370, C370 2; B370, A370; C370 1, B370; C370 1, C370 2; C370 1, A370; A370, B370; A370, C370 2; A370, A370])
let () = print_newline ()

module M371_0 = struct type t = A371 of int | B371 of int end
module M371_1 = struct type t = B371 | C371 of int | A371 of int end
let () = M371_0.(go [A371 5; B371 5] (function A371 n -> n + 0 | B371 n -> n + 1) [A371 1, A371 2; A371 1, B371 2; B371 1, A371 2; B371 1, B371 2])
let () = M371_1.(go [B371; C371 5; A371 5] (function B371 -> 0 | C371 n -> n + 1 | A371 n -> n + 2) [B371, B371; B371, C371 2; B371, A371 2; C371 1, B371; C371 1, C371 2; C371 1, A371 2; A371 1, B371; A371 1, C371 2; A371 1, A371 2])
let () = print_newline ()

module M372_0 = struct type t = A372 of int | B372 of int end
module M372_1 = struct type t = B372 of int | C372 | A372 end
let () = M372_0.(go [A372 5; B372 5] (function A372 n -> n + 0 | B372 n -> n + 1) [A372 1, A372 2; A372 1, B372 2; B372 1, A372 2; B372 1, B372 2])
let () = M372_1.(go [B372 5; C372; A372] (function B372 n -> n + 0 | C372 -> 1 | A372 -> 2) [B372 1, B372 2; B372 1, C372; B372 1, A372; C372, B372 2; C372, C372; C372, A372; A372, B372 2; A372, C372; A372, A372])
let () = print_newline ()

module M373_0 = struct type t = A373 of int | B373 of int end
module M373_1 = struct type t = B373 of int | C373 | A373 of int end
let () = M373_0.(go [A373 5; B373 5] (function A373 n -> n + 0 | B373 n -> n + 1) [A373 1, A373 2; B373 1, B373 2])
let () = M373_1.(go [B373 5; C373; A373 5] (function B373 n -> n + 0 | C373 -> 1 | A373 n -> n + 2) [B373 1, B373 2; B373 1, C373; C373, B373 2; C373, C373; C373, A373 2; A373 1, C373; A373 1, A373 2])
let () = print_newline ()

module M374_0 = struct type t = A374 of int | B374 of int end
module M374_1 = struct type t = B374 of int | C374 of int | A374 end
let () = M374_0.(go [A374 5; B374 5] (function A374 n -> n + 0 | B374 n -> n + 1) [A374 1, A374 2; A374 1, B374 2; B374 1, A374 2; B374 1, B374 2])
let () = M374_1.(go [B374 5; C374 5; A374] (function B374 n -> n + 0 | C374 n -> n + 1 | A374 -> 2) [B374 1, B374 2; B374 1, C374 2; B374 1, A374; C374 1, B374 2; C374 1, C374 2; C374 1, A374; A374, B374 2; A374, C374 2; A374, A374])
let () = print_newline ()

module M375_0 = struct type t = A375 of int | B375 of int end
module M375_1 = struct type t = B375 of int | C375 of int | A375 of int end
let () = M375_0.(go [A375 5; B375 5] (function A375 n -> n + 0 | B375 n -> n + 1) [A375 1, A375 2; B375 1, B375 2])
let () = M375_1.(go [B375 5; C375 5; A375 5] (function B375 n -> n + 0 | C375 n -> n + 1 | A375 n -> n + 2) [B375 1, B375 2; B375 1, C375 2; C375 1, B375 2; C375 1, C375 2; C375 1, A375 2; A375 1, C375 2; A375 1, A375 2])
let () = print_newline ()

module M376_0 = struct type t = A376 of int | B376 of int end
module M376_1 = struct type t = C376 | A376 | B376 end
let () = M376_0.(go [A376 5; B376 5] (function A376 n -> n + 0 | B376 n -> n + 1) [A376 1, A376 2; A376 1, B376 2; B376 1, A376 2; B376 1, B376 2])
let () = M376_1.(go [C376; A376; B376] (function C376 -> 0 | A376 -> 1 | B376 -> 2) [C376, C376; C376, A376; C376, B376; A376, C376; A376, A376; A376, B376; B376, C376; B376, A376; B376, B376])
let () = print_newline ()

module M377_0 = struct type t = A377 of int | B377 of int end
module M377_1 = struct type t = C377 | A377 | B377 of int end
let () = M377_0.(go [A377 5; B377 5] (function A377 n -> n + 0 | B377 n -> n + 1) [A377 1, A377 2; A377 1, B377 2; B377 1, A377 2; B377 1, B377 2])
let () = M377_1.(go [C377; A377; B377 5] (function C377 -> 0 | A377 -> 1 | B377 n -> n + 2) [C377, C377; C377, A377; C377, B377 2; A377, C377; A377, A377; A377, B377 2; B377 1, C377; B377 1, A377; B377 1, B377 2])
let () = print_newline ()

module M378_0 = struct type t = A378 of int | B378 of int end
module M378_1 = struct type t = C378 | A378 of int | B378 end
let () = M378_0.(go [A378 5; B378 5] (function A378 n -> n + 0 | B378 n -> n + 1) [A378 1, A378 2; A378 1, B378 2; B378 1, A378 2; B378 1, B378 2])
let () = M378_1.(go [C378; A378 5; B378] (function C378 -> 0 | A378 n -> n + 1 | B378 -> 2) [C378, C378; C378, A378 2; C378, B378; A378 1, C378; A378 1, A378 2; A378 1, B378; B378, C378; B378, A378 2; B378, B378])
let () = print_newline ()

module M379_0 = struct type t = A379 of int | B379 of int end
module M379_1 = struct type t = C379 | A379 of int | B379 of int end
let () = M379_0.(go [A379 5; B379 5] (function A379 n -> n + 0 | B379 n -> n + 1) [A379 1, A379 2; A379 1, B379 2; B379 1, A379 2; B379 1, B379 2])
let () = M379_1.(go [C379; A379 5; B379 5] (function C379 -> 0 | A379 n -> n + 1 | B379 n -> n + 2) [C379, C379; C379, A379 2; C379, B379 2; A379 1, C379; A379 1, A379 2; A379 1, B379 2; B379 1, C379; B379 1, A379 2; B379 1, B379 2])
let () = print_newline ()

module M380_0 = struct type t = A380 of int | B380 of int end
module M380_1 = struct type t = C380 of int | A380 | B380 end
let () = M380_0.(go [A380 5; B380 5] (function A380 n -> n + 0 | B380 n -> n + 1) [A380 1, A380 2; A380 1, B380 2; B380 1, A380 2; B380 1, B380 2])
let () = M380_1.(go [C380 5; A380; B380] (function C380 n -> n + 0 | A380 -> 1 | B380 -> 2) [C380 1, C380 2; C380 1, A380; C380 1, B380; A380, C380 2; A380, A380; A380, B380; B380, C380 2; B380, A380; B380, B380])
let () = print_newline ()

module M381_0 = struct type t = A381 of int | B381 of int end
module M381_1 = struct type t = C381 of int | A381 | B381 of int end
let () = M381_0.(go [A381 5; B381 5] (function A381 n -> n + 0 | B381 n -> n + 1) [A381 1, A381 2; A381 1, B381 2; B381 1, A381 2; B381 1, B381 2])
let () = M381_1.(go [C381 5; A381; B381 5] (function C381 n -> n + 0 | A381 -> 1 | B381 n -> n + 2) [C381 1, C381 2; C381 1, A381; C381 1, B381 2; A381, C381 2; A381, A381; A381, B381 2; B381 1, C381 2; B381 1, A381; B381 1, B381 2])
let () = print_newline ()

module M382_0 = struct type t = A382 of int | B382 of int end
module M382_1 = struct type t = C382 of int | A382 of int | B382 end
let () = M382_0.(go [A382 5; B382 5] (function A382 n -> n + 0 | B382 n -> n + 1) [A382 1, A382 2; A382 1, B382 2; B382 1, A382 2; B382 1, B382 2])
let () = M382_1.(go [C382 5; A382 5; B382] (function C382 n -> n + 0 | A382 n -> n + 1 | B382 -> 2) [C382 1, C382 2; C382 1, A382 2; C382 1, B382; A382 1, C382 2; A382 1, A382 2; A382 1, B382; B382, C382 2; B382, A382 2; B382, B382])
let () = print_newline ()

module M383_0 = struct type t = A383 of int | B383 of int end
module M383_1 = struct type t = C383 of int | A383 of int | B383 of int end
let () = M383_0.(go [A383 5; B383 5] (function A383 n -> n + 0 | B383 n -> n + 1) [A383 1, A383 2; A383 1, B383 2; B383 1, A383 2; B383 1, B383 2])
let () = M383_1.(go [C383 5; A383 5; B383 5] (function C383 n -> n + 0 | A383 n -> n + 1 | B383 n -> n + 2) [C383 1, C383 2; C383 1, A383 2; C383 1, B383 2; A383 1, C383 2; A383 1, A383 2; A383 1, B383 2; B383 1, C383 2; B383 1, A383 2; B383 1, B383 2])
let () = print_newline ()

module M384_0 = struct type t = A384 of int | B384 of int end
module M384_1 = struct type t = C384 | B384 | A384 end
let () = M384_0.(go [A384 5; B384 5] (function A384 n -> n + 0 | B384 n -> n + 1) [A384 1, A384 2; A384 1, B384 2; B384 1, A384 2; B384 1, B384 2])
let () = M384_1.(go [C384; B384; A384] (function C384 -> 0 | B384 -> 1 | A384 -> 2) [C384, C384; C384, B384; C384, A384; B384, C384; B384, B384; B384, A384; A384, C384; A384, B384; A384, A384])
let () = print_newline ()

module M385_0 = struct type t = A385 of int | B385 of int end
module M385_1 = struct type t = C385 | B385 | A385 of int end
let () = M385_0.(go [A385 5; B385 5] (function A385 n -> n + 0 | B385 n -> n + 1) [A385 1, A385 2; A385 1, B385 2; B385 1, A385 2; B385 1, B385 2])
let () = M385_1.(go [C385; B385; A385 5] (function C385 -> 0 | B385 -> 1 | A385 n -> n + 2) [C385, C385; C385, B385; C385, A385 2; B385, C385; B385, B385; B385, A385 2; A385 1, C385; A385 1, B385; A385 1, A385 2])
let () = print_newline ()

module M386_0 = struct type t = A386 of int | B386 of int end
module M386_1 = struct type t = C386 | B386 of int | A386 end
let () = M386_0.(go [A386 5; B386 5] (function A386 n -> n + 0 | B386 n -> n + 1) [A386 1, A386 2; A386 1, B386 2; B386 1, A386 2; B386 1, B386 2])
let () = M386_1.(go [C386; B386 5; A386] (function C386 -> 0 | B386 n -> n + 1 | A386 -> 2) [C386, C386; C386, B386 2; C386, A386; B386 1, C386; B386 1, B386 2; B386 1, A386; A386, C386; A386, B386 2; A386, A386])
let () = print_newline ()

module M387_0 = struct type t = A387 of int | B387 of int end
module M387_1 = struct type t = C387 | B387 of int | A387 of int end
let () = M387_0.(go [A387 5; B387 5] (function A387 n -> n + 0 | B387 n -> n + 1) [A387 1, A387 2; B387 1, B387 2])
let () = M387_1.(go [C387; B387 5; A387 5] (function C387 -> 0 | B387 n -> n + 1 | A387 n -> n + 2) [C387, C387; C387, B387 2; C387, A387 2; B387 1, C387; B387 1, B387 2; A387 1, C387; A387 1, A387 2])
let () = print_newline ()

module M388_0 = struct type t = A388 of int | B388 of int end
module M388_1 = struct type t = C388 of int | B388 | A388 end
let () = M388_0.(go [A388 5; B388 5] (function A388 n -> n + 0 | B388 n -> n + 1) [A388 1, A388 2; A388 1, B388 2; B388 1, A388 2; B388 1, B388 2])
let () = M388_1.(go [C388 5; B388; A388] (function C388 n -> n + 0 | B388 -> 1 | A388 -> 2) [C388 1, C388 2; C388 1, B388; C388 1, A388; B388, C388 2; B388, B388; B388, A388; A388, C388 2; A388, B388; A388, A388])
let () = print_newline ()

module M389_0 = struct type t = A389 of int | B389 of int end
module M389_1 = struct type t = C389 of int | B389 | A389 of int end
let () = M389_0.(go [A389 5; B389 5] (function A389 n -> n + 0 | B389 n -> n + 1) [A389 1, A389 2; A389 1, B389 2; B389 1, A389 2; B389 1, B389 2])
let () = M389_1.(go [C389 5; B389; A389 5] (function C389 n -> n + 0 | B389 -> 1 | A389 n -> n + 2) [C389 1, C389 2; C389 1, B389; C389 1, A389 2; B389, C389 2; B389, B389; B389, A389 2; A389 1, C389 2; A389 1, B389; A389 1, A389 2])
let () = print_newline ()

module M390_0 = struct type t = A390 of int | B390 of int end
module M390_1 = struct type t = C390 of int | B390 of int | A390 end
let () = M390_0.(go [A390 5; B390 5] (function A390 n -> n + 0 | B390 n -> n + 1) [A390 1, A390 2; A390 1, B390 2; B390 1, A390 2; B390 1, B390 2])
let () = M390_1.(go [C390 5; B390 5; A390] (function C390 n -> n + 0 | B390 n -> n + 1 | A390 -> 2) [C390 1, C390 2; C390 1, B390 2; C390 1, A390; B390 1, C390 2; B390 1, B390 2; B390 1, A390; A390, C390 2; A390, B390 2; A390, A390])
let () = print_newline ()

module M391_0 = struct type t = A391 of int | B391 of int end
module M391_1 = struct type t = C391 of int | B391 of int | A391 of int end
let () = M391_0.(go [A391 5; B391 5] (function A391 n -> n + 0 | B391 n -> n + 1) [A391 1, A391 2; B391 1, B391 2])
let () = M391_1.(go [C391 5; B391 5; A391 5] (function C391 n -> n + 0 | B391 n -> n + 1 | A391 n -> n + 2) [C391 1, C391 2; C391 1, B391 2; C391 1, A391 2; B391 1, C391 2; B391 1, B391 2; A391 1, C391 2; A391 1, A391 2])
let () = print_newline ()

module M392_0 = struct type t = A392 | B392 | C392 end
module M392_1 = struct type t = A392 end
let () = M392_0.(go [A392; B392; C392] (function A392 -> 0 | B392 -> 1 | C392 -> 2) [A392, A392; A392, B392; A392, C392; B392, A392; B392, B392; B392, C392; C392, A392; C392, B392; C392, C392])
let () = M392_1.(go [A392] (function A392 -> 0) [A392, A392])
let () = print_newline ()

module M393_0 = struct type t = A393 | B393 | C393 end
module M393_1 = struct type t = A393 of int end
let () = M393_0.(go [A393; B393; C393] (function A393 -> 0 | B393 -> 1 | C393 -> 2) [A393, A393; A393, B393; A393, C393; B393, A393; B393, B393; B393, C393; C393, A393; C393, B393; C393, C393])
let () = M393_1.(go [A393 5] (function A393 n -> n + 0) [A393 1, A393 2])
let () = print_newline ()

module M394_0 = struct type t = A394 | B394 | C394 end
module M394_1 = struct type t = B394 end
let () = M394_0.(go [A394; B394; C394] (function A394 -> 0 | B394 -> 1 | C394 -> 2) [A394, A394; A394, B394; A394, C394; B394, A394; B394, B394; B394, C394; C394, A394; C394, B394; C394, C394])
let () = M394_1.(go [B394] (function B394 -> 0) [B394, B394])
let () = print_newline ()

module M395_0 = struct type t = A395 | B395 | C395 end
module M395_1 = struct type t = B395 of int end
let () = M395_0.(go [A395; B395; C395] (function A395 -> 0 | B395 -> 1 | C395 -> 2) [A395, A395; A395, B395; A395, C395; B395, A395; B395, B395; B395, C395; C395, A395; C395, B395; C395, C395])
let () = M395_1.(go [B395 5] (function B395 n -> n + 0) [B395 1, B395 2])
let () = print_newline ()

module M396_0 = struct type t = A396 | B396 | C396 end
module M396_1 = struct type t = C396 end
let () = M396_0.(go [A396; B396; C396] (function A396 -> 0 | B396 -> 1 | C396 -> 2) [A396, A396; A396, B396; A396, C396; B396, A396; B396, B396; B396, C396; C396, A396; C396, B396; C396, C396])
let () = M396_1.(go [C396] (function C396 -> 0) [C396, C396])
let () = print_newline ()

module M397_0 = struct type t = A397 | B397 | C397 end
module M397_1 = struct type t = C397 of int end
let () = M397_0.(go [A397; B397; C397] (function A397 -> 0 | B397 -> 1 | C397 -> 2) [A397, A397; A397, B397; A397, C397; B397, A397; B397, B397; B397, C397; C397, A397; C397, B397; C397, C397])
let () = M397_1.(go [C397 5] (function C397 n -> n + 0) [C397 1, C397 2])
let () = print_newline ()

module M398_0 = struct type t = A398 | B398 | C398 end
module M398_1 = struct type t = A398 | B398 end
let () = M398_0.(go [A398; B398; C398] (function A398 -> 0 | B398 -> 1 | C398 -> 2) [A398, A398; A398, B398; A398, C398; B398, A398; B398, B398; B398, C398; C398, A398; C398, B398; C398, C398])
let () = M398_1.(go [A398; B398] (function A398 -> 0 | B398 -> 1) [A398, A398; A398, B398; B398, A398; B398, B398])
let () = print_newline ()

module M399_0 = struct type t = A399 | B399 | C399 end
module M399_1 = struct type t = A399 | B399 of int end
let () = M399_0.(go [A399; B399; C399] (function A399 -> 0 | B399 -> 1 | C399 -> 2) [A399, A399; A399, B399; A399, C399; B399, A399; B399, B399; B399, C399; C399, A399; C399, B399; C399, C399])
let () = M399_1.(go [A399; B399 5] (function A399 -> 0 | B399 n -> n + 1) [A399, A399; A399, B399 2; B399 1, A399; B399 1, B399 2])
let () = print_newline ()

module M400_0 = struct type t = A400 | B400 | C400 end
module M400_1 = struct type t = A400 of int | B400 end
let () = M400_0.(go [A400; B400; C400] (function A400 -> 0 | B400 -> 1 | C400 -> 2) [A400, A400; A400, B400; A400, C400; B400, A400; B400, B400; B400, C400; C400, A400; C400, B400; C400, C400])
let () = M400_1.(go [A400 5; B400] (function A400 n -> n + 0 | B400 -> 1) [A400 1, A400 2; A400 1, B400; B400, A400 2; B400, B400])
let () = print_newline ()

module M401_0 = struct type t = A401 | B401 | C401 end
module M401_1 = struct type t = A401 of int | B401 of int end
let () = M401_0.(go [A401; B401; C401] (function A401 -> 0 | B401 -> 1 | C401 -> 2) [A401, A401; A401, B401; A401, C401; B401, A401; B401, B401; B401, C401; C401, A401; C401, B401; C401, C401])
let () = M401_1.(go [A401 5; B401 5] (function A401 n -> n + 0 | B401 n -> n + 1) [A401 1, A401 2; A401 1, B401 2; B401 1, A401 2; B401 1, B401 2])
let () = print_newline ()

module M402_0 = struct type t = A402 | B402 | C402 end
module M402_1 = struct type t = A402 | C402 end
let () = M402_0.(go [A402; B402; C402] (function A402 -> 0 | B402 -> 1 | C402 -> 2) [A402, A402; A402, B402; A402, C402; B402, A402; B402, B402; B402, C402; C402, A402; C402, B402; C402, C402])
let () = M402_1.(go [A402; C402] (function A402 -> 0 | C402 -> 1) [A402, A402; A402, C402; C402, A402; C402, C402])
let () = print_newline ()

module M403_0 = struct type t = A403 | B403 | C403 end
module M403_1 = struct type t = A403 | C403 of int end
let () = M403_0.(go [A403; B403; C403] (function A403 -> 0 | B403 -> 1 | C403 -> 2) [A403, A403; A403, B403; A403, C403; B403, A403; B403, B403; B403, C403; C403, A403; C403, B403; C403, C403])
let () = M403_1.(go [A403; C403 5] (function A403 -> 0 | C403 n -> n + 1) [A403, A403; A403, C403 2; C403 1, A403; C403 1, C403 2])
let () = print_newline ()

module M404_0 = struct type t = A404 | B404 | C404 end
module M404_1 = struct type t = A404 of int | C404 end
let () = M404_0.(go [A404; B404; C404] (function A404 -> 0 | B404 -> 1 | C404 -> 2) [A404, A404; A404, B404; A404, C404; B404, A404; B404, B404; B404, C404; C404, A404; C404, B404; C404, C404])
let () = M404_1.(go [A404 5; C404] (function A404 n -> n + 0 | C404 -> 1) [A404 1, A404 2; A404 1, C404; C404, A404 2; C404, C404])
let () = print_newline ()

module M405_0 = struct type t = A405 | B405 | C405 end
module M405_1 = struct type t = A405 of int | C405 of int end
let () = M405_0.(go [A405; B405; C405] (function A405 -> 0 | B405 -> 1 | C405 -> 2) [A405, A405; A405, B405; A405, C405; B405, A405; B405, B405; B405, C405; C405, A405; C405, B405; C405, C405])
let () = M405_1.(go [A405 5; C405 5] (function A405 n -> n + 0 | C405 n -> n + 1) [A405 1, A405 2; A405 1, C405 2; C405 1, A405 2; C405 1, C405 2])
let () = print_newline ()

module M406_0 = struct type t = A406 | B406 | C406 end
module M406_1 = struct type t = B406 | A406 end
let () = M406_0.(go [A406; B406; C406] (function A406 -> 0 | B406 -> 1 | C406 -> 2) [A406, A406; A406, C406; B406, B406; B406, C406; C406, A406; C406, B406; C406, C406])
let () = M406_1.(go [B406; A406] (function B406 -> 0 | A406 -> 1) [B406, B406; A406, A406])
let () = print_newline ()

module M407_0 = struct type t = A407 | B407 | C407 end
module M407_1 = struct type t = B407 | A407 of int end
let () = M407_0.(go [A407; B407; C407] (function A407 -> 0 | B407 -> 1 | C407 -> 2) [A407, A407; A407, B407; A407, C407; B407, A407; B407, B407; B407, C407; C407, A407; C407, B407; C407, C407])
let () = M407_1.(go [B407; A407 5] (function B407 -> 0 | A407 n -> n + 1) [B407, B407; B407, A407 2; A407 1, B407; A407 1, A407 2])
let () = print_newline ()

module M408_0 = struct type t = A408 | B408 | C408 end
module M408_1 = struct type t = B408 of int | A408 end
let () = M408_0.(go [A408; B408; C408] (function A408 -> 0 | B408 -> 1 | C408 -> 2) [A408, A408; A408, B408; A408, C408; B408, A408; B408, B408; B408, C408; C408, A408; C408, B408; C408, C408])
let () = M408_1.(go [B408 5; A408] (function B408 n -> n + 0 | A408 -> 1) [B408 1, B408 2; B408 1, A408; A408, B408 2; A408, A408])
let () = print_newline ()

module M409_0 = struct type t = A409 | B409 | C409 end
module M409_1 = struct type t = B409 of int | A409 of int end
let () = M409_0.(go [A409; B409; C409] (function A409 -> 0 | B409 -> 1 | C409 -> 2) [A409, A409; A409, B409; A409, C409; B409, A409; B409, B409; B409, C409; C409, A409; C409, B409; C409, C409])
let () = M409_1.(go [B409 5; A409 5] (function B409 n -> n + 0 | A409 n -> n + 1) [B409 1, B409 2; B409 1, A409 2; A409 1, B409 2; A409 1, A409 2])
let () = print_newline ()

module M410_0 = struct type t = A410 | B410 | C410 end
module M410_1 = struct type t = B410 | C410 end
let () = M410_0.(go [A410; B410; C410] (function A410 -> 0 | B410 -> 1 | C410 -> 2) [A410, A410; A410, B410; A410, C410; B410, A410; B410, B410; B410, C410; C410, A410; C410, B410; C410, C410])
let () = M410_1.(go [B410; C410] (function B410 -> 0 | C410 -> 1) [B410, B410; B410, C410; C410, B410; C410, C410])
let () = print_newline ()

module M411_0 = struct type t = A411 | B411 | C411 end
module M411_1 = struct type t = B411 | C411 of int end
let () = M411_0.(go [A411; B411; C411] (function A411 -> 0 | B411 -> 1 | C411 -> 2) [A411, A411; A411, B411; A411, C411; B411, A411; B411, B411; B411, C411; C411, A411; C411, B411; C411, C411])
let () = M411_1.(go [B411; C411 5] (function B411 -> 0 | C411 n -> n + 1) [B411, B411; B411, C411 2; C411 1, B411; C411 1, C411 2])
let () = print_newline ()

module M412_0 = struct type t = A412 | B412 | C412 end
module M412_1 = struct type t = B412 of int | C412 end
let () = M412_0.(go [A412; B412; C412] (function A412 -> 0 | B412 -> 1 | C412 -> 2) [A412, A412; A412, B412; A412, C412; B412, A412; B412, B412; B412, C412; C412, A412; C412, B412; C412, C412])
let () = M412_1.(go [B412 5; C412] (function B412 n -> n + 0 | C412 -> 1) [B412 1, B412 2; B412 1, C412; C412, B412 2; C412, C412])
let () = print_newline ()

module M413_0 = struct type t = A413 | B413 | C413 end
module M413_1 = struct type t = B413 of int | C413 of int end
let () = M413_0.(go [A413; B413; C413] (function A413 -> 0 | B413 -> 1 | C413 -> 2) [A413, A413; A413, B413; A413, C413; B413, A413; B413, B413; B413, C413; C413, A413; C413, B413; C413, C413])
let () = M413_1.(go [B413 5; C413 5] (function B413 n -> n + 0 | C413 n -> n + 1) [B413 1, B413 2; B413 1, C413 2; C413 1, B413 2; C413 1, C413 2])
let () = print_newline ()

module M414_0 = struct type t = A414 | B414 | C414 end
module M414_1 = struct type t = C414 | A414 end
let () = M414_0.(go [A414; B414; C414] (function A414 -> 0 | B414 -> 1 | C414 -> 2) [A414, A414; A414, B414; B414, A414; B414, B414; B414, C414; C414, B414; C414, C414])
let () = M414_1.(go [C414; A414] (function C414 -> 0 | A414 -> 1) [C414, C414; A414, A414])
let () = print_newline ()

module M415_0 = struct type t = A415 | B415 | C415 end
module M415_1 = struct type t = C415 | A415 of int end
let () = M415_0.(go [A415; B415; C415] (function A415 -> 0 | B415 -> 1 | C415 -> 2) [A415, A415; A415, B415; A415, C415; B415, A415; B415, B415; B415, C415; C415, A415; C415, B415; C415, C415])
let () = M415_1.(go [C415; A415 5] (function C415 -> 0 | A415 n -> n + 1) [C415, C415; C415, A415 2; A415 1, C415; A415 1, A415 2])
let () = print_newline ()

module M416_0 = struct type t = A416 | B416 | C416 end
module M416_1 = struct type t = C416 of int | A416 end
let () = M416_0.(go [A416; B416; C416] (function A416 -> 0 | B416 -> 1 | C416 -> 2) [A416, A416; A416, B416; A416, C416; B416, A416; B416, B416; B416, C416; C416, A416; C416, B416; C416, C416])
let () = M416_1.(go [C416 5; A416] (function C416 n -> n + 0 | A416 -> 1) [C416 1, C416 2; C416 1, A416; A416, C416 2; A416, A416])
let () = print_newline ()

module M417_0 = struct type t = A417 | B417 | C417 end
module M417_1 = struct type t = C417 of int | A417 of int end
let () = M417_0.(go [A417; B417; C417] (function A417 -> 0 | B417 -> 1 | C417 -> 2) [A417, A417; A417, B417; A417, C417; B417, A417; B417, B417; B417, C417; C417, A417; C417, B417; C417, C417])
let () = M417_1.(go [C417 5; A417 5] (function C417 n -> n + 0 | A417 n -> n + 1) [C417 1, C417 2; C417 1, A417 2; A417 1, C417 2; A417 1, A417 2])
let () = print_newline ()

module M418_0 = struct type t = A418 | B418 | C418 end
module M418_1 = struct type t = C418 | B418 end
let () = M418_0.(go [A418; B418; C418] (function A418 -> 0 | B418 -> 1 | C418 -> 2) [A418, A418; A418, B418; A418, C418; B418, A418; B418, B418; C418, A418; C418, C418])
let () = M418_1.(go [C418; B418] (function C418 -> 0 | B418 -> 1) [C418, C418; B418, B418])
let () = print_newline ()

module M419_0 = struct type t = A419 | B419 | C419 end
module M419_1 = struct type t = C419 | B419 of int end
let () = M419_0.(go [A419; B419; C419] (function A419 -> 0 | B419 -> 1 | C419 -> 2) [A419, A419; A419, B419; A419, C419; B419, A419; B419, B419; B419, C419; C419, A419; C419, B419; C419, C419])
let () = M419_1.(go [C419; B419 5] (function C419 -> 0 | B419 n -> n + 1) [C419, C419; C419, B419 2; B419 1, C419; B419 1, B419 2])
let () = print_newline ()

module M420_0 = struct type t = A420 | B420 | C420 end
module M420_1 = struct type t = C420 of int | B420 end
let () = M420_0.(go [A420; B420; C420] (function A420 -> 0 | B420 -> 1 | C420 -> 2) [A420, A420; A420, B420; A420, C420; B420, A420; B420, B420; B420, C420; C420, A420; C420, B420; C420, C420])
let () = M420_1.(go [C420 5; B420] (function C420 n -> n + 0 | B420 -> 1) [C420 1, C420 2; C420 1, B420; B420, C420 2; B420, B420])
let () = print_newline ()

module M421_0 = struct type t = A421 | B421 | C421 end
module M421_1 = struct type t = C421 of int | B421 of int end
let () = M421_0.(go [A421; B421; C421] (function A421 -> 0 | B421 -> 1 | C421 -> 2) [A421, A421; A421, B421; A421, C421; B421, A421; B421, B421; B421, C421; C421, A421; C421, B421; C421, C421])
let () = M421_1.(go [C421 5; B421 5] (function C421 n -> n + 0 | B421 n -> n + 1) [C421 1, C421 2; C421 1, B421 2; B421 1, C421 2; B421 1, B421 2])
let () = print_newline ()

module M422_0 = struct type t = A422 | B422 | C422 end
module M422_1 = struct type t = A422 | B422 | C422 end
let () = M422_0.(go [A422; B422; C422] (function A422 -> 0 | B422 -> 1 | C422 -> 2) [A422, A422; A422, B422; A422, C422; B422, A422; B422, B422; B422, C422; C422, A422; C422, B422; C422, C422])
let () = M422_1.(go [A422; B422; C422] (function A422 -> 0 | B422 -> 1 | C422 -> 2) [A422, A422; A422, B422; A422, C422; B422, A422; B422, B422; B422, C422; C422, A422; C422, B422; C422, C422])
let () = print_newline ()

module M423_0 = struct type t = A423 | B423 | C423 end
module M423_1 = struct type t = A423 | B423 | C423 of int end
let () = M423_0.(go [A423; B423; C423] (function A423 -> 0 | B423 -> 1 | C423 -> 2) [A423, A423; A423, B423; A423, C423; B423, A423; B423, B423; B423, C423; C423, A423; C423, B423; C423, C423])
let () = M423_1.(go [A423; B423; C423 5] (function A423 -> 0 | B423 -> 1 | C423 n -> n + 2) [A423, A423; A423, B423; A423, C423 2; B423, A423; B423, B423; B423, C423 2; C423 1, A423; C423 1, B423; C423 1, C423 2])
let () = print_newline ()

module M424_0 = struct type t = A424 | B424 | C424 end
module M424_1 = struct type t = A424 | B424 of int | C424 end
let () = M424_0.(go [A424; B424; C424] (function A424 -> 0 | B424 -> 1 | C424 -> 2) [A424, A424; A424, B424; A424, C424; B424, A424; B424, B424; B424, C424; C424, A424; C424, B424; C424, C424])
let () = M424_1.(go [A424; B424 5; C424] (function A424 -> 0 | B424 n -> n + 1 | C424 -> 2) [A424, A424; A424, B424 2; A424, C424; B424 1, A424; B424 1, B424 2; B424 1, C424; C424, A424; C424, B424 2; C424, C424])
let () = print_newline ()

module M425_0 = struct type t = A425 | B425 | C425 end
module M425_1 = struct type t = A425 | B425 of int | C425 of int end
let () = M425_0.(go [A425; B425; C425] (function A425 -> 0 | B425 -> 1 | C425 -> 2) [A425, A425; A425, B425; A425, C425; B425, A425; B425, B425; B425, C425; C425, A425; C425, B425; C425, C425])
let () = M425_1.(go [A425; B425 5; C425 5] (function A425 -> 0 | B425 n -> n + 1 | C425 n -> n + 2) [A425, A425; A425, B425 2; A425, C425 2; B425 1, A425; B425 1, B425 2; B425 1, C425 2; C425 1, A425; C425 1, B425 2; C425 1, C425 2])
let () = print_newline ()

module M426_0 = struct type t = A426 | B426 | C426 end
module M426_1 = struct type t = A426 of int | B426 | C426 end
let () = M426_0.(go [A426; B426; C426] (function A426 -> 0 | B426 -> 1 | C426 -> 2) [A426, A426; A426, B426; A426, C426; B426, A426; B426, B426; B426, C426; C426, A426; C426, B426; C426, C426])
let () = M426_1.(go [A426 5; B426; C426] (function A426 n -> n + 0 | B426 -> 1 | C426 -> 2) [A426 1, A426 2; A426 1, B426; A426 1, C426; B426, A426 2; B426, B426; B426, C426; C426, A426 2; C426, B426; C426, C426])
let () = print_newline ()

module M427_0 = struct type t = A427 | B427 | C427 end
module M427_1 = struct type t = A427 of int | B427 | C427 of int end
let () = M427_0.(go [A427; B427; C427] (function A427 -> 0 | B427 -> 1 | C427 -> 2) [A427, A427; A427, B427; A427, C427; B427, A427; B427, B427; B427, C427; C427, A427; C427, B427; C427, C427])
let () = M427_1.(go [A427 5; B427; C427 5] (function A427 n -> n + 0 | B427 -> 1 | C427 n -> n + 2) [A427 1, A427 2; A427 1, B427; A427 1, C427 2; B427, A427 2; B427, B427; B427, C427 2; C427 1, A427 2; C427 1, B427; C427 1, C427 2])
let () = print_newline ()

module M428_0 = struct type t = A428 | B428 | C428 end
module M428_1 = struct type t = A428 of int | B428 of int | C428 end
let () = M428_0.(go [A428; B428; C428] (function A428 -> 0 | B428 -> 1 | C428 -> 2) [A428, A428; A428, B428; A428, C428; B428, A428; B428, B428; B428, C428; C428, A428; C428, B428; C428, C428])
let () = M428_1.(go [A428 5; B428 5; C428] (function A428 n -> n + 0 | B428 n -> n + 1 | C428 -> 2) [A428 1, A428 2; A428 1, B428 2; A428 1, C428; B428 1, A428 2; B428 1, B428 2; B428 1, C428; C428, A428 2; C428, B428 2; C428, C428])
let () = print_newline ()

module M429_0 = struct type t = A429 | B429 | C429 end
module M429_1 = struct type t = A429 of int | B429 of int | C429 of int end
let () = M429_0.(go [A429; B429; C429] (function A429 -> 0 | B429 -> 1 | C429 -> 2) [A429, A429; A429, B429; A429, C429; B429, A429; B429, B429; B429, C429; C429, A429; C429, B429; C429, C429])
let () = M429_1.(go [A429 5; B429 5; C429 5] (function A429 n -> n + 0 | B429 n -> n + 1 | C429 n -> n + 2) [A429 1, A429 2; A429 1, B429 2; A429 1, C429 2; B429 1, A429 2; B429 1, B429 2; B429 1, C429 2; C429 1, A429 2; C429 1, B429 2; C429 1, C429 2])
let () = print_newline ()

module M430_0 = struct type t = A430 | B430 | C430 end
module M430_1 = struct type t = A430 | C430 | B430 end
let () = M430_0.(go [A430; B430; C430] (function A430 -> 0 | B430 -> 1 | C430 -> 2) [A430, A430; A430, B430; A430, C430; B430, A430; B430, B430; C430, A430; C430, C430])
let () = M430_1.(go [A430; C430; B430] (function A430 -> 0 | C430 -> 1 | B430 -> 2) [A430, A430; A430, C430; A430, B430; C430, A430; C430, C430; B430, A430; B430, B430])
let () = print_newline ()

module M431_0 = struct type t = A431 | B431 | C431 end
module M431_1 = struct type t = A431 | C431 | B431 of int end
let () = M431_0.(go [A431; B431; C431] (function A431 -> 0 | B431 -> 1 | C431 -> 2) [A431, A431; A431, B431; A431, C431; B431, A431; B431, B431; B431, C431; C431, A431; C431, B431; C431, C431])
let () = M431_1.(go [A431; C431; B431 5] (function A431 -> 0 | C431 -> 1 | B431 n -> n + 2) [A431, A431; A431, C431; A431, B431 2; C431, A431; C431, C431; C431, B431 2; B431 1, A431; B431 1, C431; B431 1, B431 2])
let () = print_newline ()

module M432_0 = struct type t = A432 | B432 | C432 end
module M432_1 = struct type t = A432 | C432 of int | B432 end
let () = M432_0.(go [A432; B432; C432] (function A432 -> 0 | B432 -> 1 | C432 -> 2) [A432, A432; A432, B432; A432, C432; B432, A432; B432, B432; B432, C432; C432, A432; C432, B432; C432, C432])
let () = M432_1.(go [A432; C432 5; B432] (function A432 -> 0 | C432 n -> n + 1 | B432 -> 2) [A432, A432; A432, C432 2; A432, B432; C432 1, A432; C432 1, C432 2; C432 1, B432; B432, A432; B432, C432 2; B432, B432])
let () = print_newline ()

module M433_0 = struct type t = A433 | B433 | C433 end
module M433_1 = struct type t = A433 | C433 of int | B433 of int end
let () = M433_0.(go [A433; B433; C433] (function A433 -> 0 | B433 -> 1 | C433 -> 2) [A433, A433; A433, B433; A433, C433; B433, A433; B433, B433; B433, C433; C433, A433; C433, B433; C433, C433])
let () = M433_1.(go [A433; C433 5; B433 5] (function A433 -> 0 | C433 n -> n + 1 | B433 n -> n + 2) [A433, A433; A433, C433 2; A433, B433 2; C433 1, A433; C433 1, C433 2; C433 1, B433 2; B433 1, A433; B433 1, C433 2; B433 1, B433 2])
let () = print_newline ()

module M434_0 = struct type t = A434 | B434 | C434 end
module M434_1 = struct type t = A434 of int | C434 | B434 end
let () = M434_0.(go [A434; B434; C434] (function A434 -> 0 | B434 -> 1 | C434 -> 2) [A434, A434; A434, B434; A434, C434; B434, A434; B434, B434; C434, A434; C434, C434])
let () = M434_1.(go [A434 5; C434; B434] (function A434 n -> n + 0 | C434 -> 1 | B434 -> 2) [A434 1, A434 2; A434 1, C434; A434 1, B434; C434, A434 2; C434, C434; B434, A434 2; B434, B434])
let () = print_newline ()

module M435_0 = struct type t = A435 | B435 | C435 end
module M435_1 = struct type t = A435 of int | C435 | B435 of int end
let () = M435_0.(go [A435; B435; C435] (function A435 -> 0 | B435 -> 1 | C435 -> 2) [A435, A435; A435, B435; A435, C435; B435, A435; B435, B435; B435, C435; C435, A435; C435, B435; C435, C435])
let () = M435_1.(go [A435 5; C435; B435 5] (function A435 n -> n + 0 | C435 -> 1 | B435 n -> n + 2) [A435 1, A435 2; A435 1, C435; A435 1, B435 2; C435, A435 2; C435, C435; C435, B435 2; B435 1, A435 2; B435 1, C435; B435 1, B435 2])
let () = print_newline ()

module M436_0 = struct type t = A436 | B436 | C436 end
module M436_1 = struct type t = A436 of int | C436 of int | B436 end
let () = M436_0.(go [A436; B436; C436] (function A436 -> 0 | B436 -> 1 | C436 -> 2) [A436, A436; A436, B436; A436, C436; B436, A436; B436, B436; B436, C436; C436, A436; C436, B436; C436, C436])
let () = M436_1.(go [A436 5; C436 5; B436] (function A436 n -> n + 0 | C436 n -> n + 1 | B436 -> 2) [A436 1, A436 2; A436 1, C436 2; A436 1, B436; C436 1, A436 2; C436 1, C436 2; C436 1, B436; B436, A436 2; B436, C436 2; B436, B436])
let () = print_newline ()

module M437_0 = struct type t = A437 | B437 | C437 end
module M437_1 = struct type t = A437 of int | C437 of int | B437 of int end
let () = M437_0.(go [A437; B437; C437] (function A437 -> 0 | B437 -> 1 | C437 -> 2) [A437, A437; A437, B437; A437, C437; B437, A437; B437, B437; B437, C437; C437, A437; C437, B437; C437, C437])
let () = M437_1.(go [A437 5; C437 5; B437 5] (function A437 n -> n + 0 | C437 n -> n + 1 | B437 n -> n + 2) [A437 1, A437 2; A437 1, C437 2; A437 1, B437 2; C437 1, A437 2; C437 1, C437 2; C437 1, B437 2; B437 1, A437 2; B437 1, C437 2; B437 1, B437 2])
let () = print_newline ()

module M438_0 = struct type t = A438 | B438 | C438 end
module M438_1 = struct type t = B438 | A438 | C438 end
let () = M438_0.(go [A438; B438; C438] (function A438 -> 0 | B438 -> 1 | C438 -> 2) [A438, A438; A438, C438; B438, B438; B438, C438; C438, A438; C438, B438; C438, C438])
let () = M438_1.(go [B438; A438; C438] (function B438 -> 0 | A438 -> 1 | C438 -> 2) [B438, B438; B438, C438; A438, A438; A438, C438; C438, B438; C438, A438; C438, C438])
let () = print_newline ()

module M439_0 = struct type t = A439 | B439 | C439 end
module M439_1 = struct type t = B439 | A439 | C439 of int end
let () = M439_0.(go [A439; B439; C439] (function A439 -> 0 | B439 -> 1 | C439 -> 2) [A439, A439; A439, C439; B439, B439; B439, C439; C439, A439; C439, B439; C439, C439])
let () = M439_1.(go [B439; A439; C439 5] (function B439 -> 0 | A439 -> 1 | C439 n -> n + 2) [B439, B439; B439, C439 2; A439, A439; A439, C439 2; C439 1, B439; C439 1, A439; C439 1, C439 2])
let () = print_newline ()

module M440_0 = struct type t = A440 | B440 | C440 end
module M440_1 = struct type t = B440 | A440 of int | C440 end
let () = M440_0.(go [A440; B440; C440] (function A440 -> 0 | B440 -> 1 | C440 -> 2) [A440, A440; A440, B440; A440, C440; B440, A440; B440, B440; B440, C440; C440, A440; C440, B440; C440, C440])
let () = M440_1.(go [B440; A440 5; C440] (function B440 -> 0 | A440 n -> n + 1 | C440 -> 2) [B440, B440; B440, A440 2; B440, C440; A440 1, B440; A440 1, A440 2; A440 1, C440; C440, B440; C440, A440 2; C440, C440])
let () = print_newline ()

module M441_0 = struct type t = A441 | B441 | C441 end
module M441_1 = struct type t = B441 | A441 of int | C441 of int end
let () = M441_0.(go [A441; B441; C441] (function A441 -> 0 | B441 -> 1 | C441 -> 2) [A441, A441; A441, B441; A441, C441; B441, A441; B441, B441; B441, C441; C441, A441; C441, B441; C441, C441])
let () = M441_1.(go [B441; A441 5; C441 5] (function B441 -> 0 | A441 n -> n + 1 | C441 n -> n + 2) [B441, B441; B441, A441 2; B441, C441 2; A441 1, B441; A441 1, A441 2; A441 1, C441 2; C441 1, B441; C441 1, A441 2; C441 1, C441 2])
let () = print_newline ()

module M442_0 = struct type t = A442 | B442 | C442 end
module M442_1 = struct type t = B442 of int | A442 | C442 end
let () = M442_0.(go [A442; B442; C442] (function A442 -> 0 | B442 -> 1 | C442 -> 2) [A442, A442; A442, B442; A442, C442; B442, A442; B442, B442; B442, C442; C442, A442; C442, B442; C442, C442])
let () = M442_1.(go [B442 5; A442; C442] (function B442 n -> n + 0 | A442 -> 1 | C442 -> 2) [B442 1, B442 2; B442 1, A442; B442 1, C442; A442, B442 2; A442, A442; A442, C442; C442, B442 2; C442, A442; C442, C442])
let () = print_newline ()

module M443_0 = struct type t = A443 | B443 | C443 end
module M443_1 = struct type t = B443 of int | A443 | C443 of int end
let () = M443_0.(go [A443; B443; C443] (function A443 -> 0 | B443 -> 1 | C443 -> 2) [A443, A443; A443, B443; A443, C443; B443, A443; B443, B443; B443, C443; C443, A443; C443, B443; C443, C443])
let () = M443_1.(go [B443 5; A443; C443 5] (function B443 n -> n + 0 | A443 -> 1 | C443 n -> n + 2) [B443 1, B443 2; B443 1, A443; B443 1, C443 2; A443, B443 2; A443, A443; A443, C443 2; C443 1, B443 2; C443 1, A443; C443 1, C443 2])
let () = print_newline ()

module M444_0 = struct type t = A444 | B444 | C444 end
module M444_1 = struct type t = B444 of int | A444 of int | C444 end
let () = M444_0.(go [A444; B444; C444] (function A444 -> 0 | B444 -> 1 | C444 -> 2) [A444, A444; A444, B444; A444, C444; B444, A444; B444, B444; B444, C444; C444, A444; C444, B444; C444, C444])
let () = M444_1.(go [B444 5; A444 5; C444] (function B444 n -> n + 0 | A444 n -> n + 1 | C444 -> 2) [B444 1, B444 2; B444 1, A444 2; B444 1, C444; A444 1, B444 2; A444 1, A444 2; A444 1, C444; C444, B444 2; C444, A444 2; C444, C444])
let () = print_newline ()

module M445_0 = struct type t = A445 | B445 | C445 end
module M445_1 = struct type t = B445 of int | A445 of int | C445 of int end
let () = M445_0.(go [A445; B445; C445] (function A445 -> 0 | B445 -> 1 | C445 -> 2) [A445, A445; A445, B445; A445, C445; B445, A445; B445, B445; B445, C445; C445, A445; C445, B445; C445, C445])
let () = M445_1.(go [B445 5; A445 5; C445 5] (function B445 n -> n + 0 | A445 n -> n + 1 | C445 n -> n + 2) [B445 1, B445 2; B445 1, A445 2; B445 1, C445 2; A445 1, B445 2; A445 1, A445 2; A445 1, C445 2; C445 1, B445 2; C445 1, A445 2; C445 1, C445 2])
let () = print_newline ()

module M446_0 = struct type t = A446 | B446 | C446 end
module M446_1 = struct type t = B446 | C446 | A446 end
let () = M446_0.(go [A446; B446; C446] (function A446 -> 0 | B446 -> 1 | C446 -> 2) [A446, A446; B446, B446; B446, C446; C446, B446; C446, C446])
let () = M446_1.(go [B446; C446; A446] (function B446 -> 0 | C446 -> 1 | A446 -> 2) [B446, B446; B446, C446; C446, B446; C446, C446; A446, A446])
let () = print_newline ()

module M447_0 = struct type t = A447 | B447 | C447 end
module M447_1 = struct type t = B447 | C447 | A447 of int end
let () = M447_0.(go [A447; B447; C447] (function A447 -> 0 | B447 -> 1 | C447 -> 2) [A447, A447; A447, B447; A447, C447; B447, A447; B447, B447; B447, C447; C447, A447; C447, B447; C447, C447])
let () = M447_1.(go [B447; C447; A447 5] (function B447 -> 0 | C447 -> 1 | A447 n -> n + 2) [B447, B447; B447, C447; B447, A447 2; C447, B447; C447, C447; C447, A447 2; A447 1, B447; A447 1, C447; A447 1, A447 2])
let () = print_newline ()

module M448_0 = struct type t = A448 | B448 | C448 end
module M448_1 = struct type t = B448 | C448 of int | A448 end
let () = M448_0.(go [A448; B448; C448] (function A448 -> 0 | B448 -> 1 | C448 -> 2) [A448, A448; A448, C448; B448, B448; B448, C448; C448, A448; C448, B448; C448, C448])
let () = M448_1.(go [B448; C448 5; A448] (function B448 -> 0 | C448 n -> n + 1 | A448 -> 2) [B448, B448; B448, C448 2; C448 1, B448; C448 1, C448 2; C448 1, A448; A448, C448 2; A448, A448])
let () = print_newline ()

module M449_0 = struct type t = A449 | B449 | C449 end
module M449_1 = struct type t = B449 | C449 of int | A449 of int end
let () = M449_0.(go [A449; B449; C449] (function A449 -> 0 | B449 -> 1 | C449 -> 2) [A449, A449; A449, B449; A449, C449; B449, A449; B449, B449; B449, C449; C449, A449; C449, B449; C449, C449])
let () = M449_1.(go [B449; C449 5; A449 5] (function B449 -> 0 | C449 n -> n + 1 | A449 n -> n + 2) [B449, B449; B449, C449 2; B449, A449 2; C449 1, B449; C449 1, C449 2; C449 1, A449 2; A449 1, B449; A449 1, C449 2; A449 1, A449 2])
let () = print_newline ()

module M450_0 = struct type t = A450 | B450 | C450 end
module M450_1 = struct type t = B450 of int | C450 | A450 end
let () = M450_0.(go [A450; B450; C450] (function A450 -> 0 | B450 -> 1 | C450 -> 2) [A450, A450; A450, B450; B450, A450; B450, B450; B450, C450; C450, B450; C450, C450])
let () = M450_1.(go [B450 5; C450; A450] (function B450 n -> n + 0 | C450 -> 1 | A450 -> 2) [B450 1, B450 2; B450 1, C450; B450 1, A450; C450, B450 2; C450, C450; A450, B450 2; A450, A450])
let () = print_newline ()

module M451_0 = struct type t = A451 | B451 | C451 end
module M451_1 = struct type t = B451 of int | C451 | A451 of int end
let () = M451_0.(go [A451; B451; C451] (function A451 -> 0 | B451 -> 1 | C451 -> 2) [A451, A451; A451, B451; A451, C451; B451, A451; B451, B451; B451, C451; C451, A451; C451, B451; C451, C451])
let () = M451_1.(go [B451 5; C451; A451 5] (function B451 n -> n + 0 | C451 -> 1 | A451 n -> n + 2) [B451 1, B451 2; B451 1, C451; B451 1, A451 2; C451, B451 2; C451, C451; C451, A451 2; A451 1, B451 2; A451 1, C451; A451 1, A451 2])
let () = print_newline ()

module M452_0 = struct type t = A452 | B452 | C452 end
module M452_1 = struct type t = B452 of int | C452 of int | A452 end
let () = M452_0.(go [A452; B452; C452] (function A452 -> 0 | B452 -> 1 | C452 -> 2) [A452, A452; A452, B452; A452, C452; B452, A452; B452, B452; B452, C452; C452, A452; C452, B452; C452, C452])
let () = M452_1.(go [B452 5; C452 5; A452] (function B452 n -> n + 0 | C452 n -> n + 1 | A452 -> 2) [B452 1, B452 2; B452 1, C452 2; B452 1, A452; C452 1, B452 2; C452 1, C452 2; C452 1, A452; A452, B452 2; A452, C452 2; A452, A452])
let () = print_newline ()

module M453_0 = struct type t = A453 | B453 | C453 end
module M453_1 = struct type t = B453 of int | C453 of int | A453 of int end
let () = M453_0.(go [A453; B453; C453] (function A453 -> 0 | B453 -> 1 | C453 -> 2) [A453, A453; A453, B453; A453, C453; B453, A453; B453, B453; B453, C453; C453, A453; C453, B453; C453, C453])
let () = M453_1.(go [B453 5; C453 5; A453 5] (function B453 n -> n + 0 | C453 n -> n + 1 | A453 n -> n + 2) [B453 1, B453 2; B453 1, C453 2; B453 1, A453 2; C453 1, B453 2; C453 1, C453 2; C453 1, A453 2; A453 1, B453 2; A453 1, C453 2; A453 1, A453 2])
let () = print_newline ()

module M454_0 = struct type t = A454 | B454 | C454 end
module M454_1 = struct type t = C454 | A454 | B454 end
let () = M454_0.(go [A454; B454; C454] (function A454 -> 0 | B454 -> 1 | C454 -> 2) [A454, A454; A454, B454; B454, A454; B454, B454; C454, C454])
let () = M454_1.(go [C454; A454; B454] (function C454 -> 0 | A454 -> 1 | B454 -> 2) [C454, C454; A454, A454; A454, B454; B454, A454; B454, B454])
let () = print_newline ()

module M455_0 = struct type t = A455 | B455 | C455 end
module M455_1 = struct type t = C455 | A455 | B455 of int end
let () = M455_0.(go [A455; B455; C455] (function A455 -> 0 | B455 -> 1 | C455 -> 2) [A455, A455; A455, B455; B455, A455; B455, B455; B455, C455; C455, B455; C455, C455])
let () = M455_1.(go [C455; A455; B455 5] (function C455 -> 0 | A455 -> 1 | B455 n -> n + 2) [C455, C455; C455, B455 2; A455, A455; A455, B455 2; B455 1, C455; B455 1, A455; B455 1, B455 2])
let () = print_newline ()

module M456_0 = struct type t = A456 | B456 | C456 end
module M456_1 = struct type t = C456 | A456 of int | B456 end
let () = M456_0.(go [A456; B456; C456] (function A456 -> 0 | B456 -> 1 | C456 -> 2) [A456, A456; A456, B456; A456, C456; B456, A456; B456, B456; C456, A456; C456, C456])
let () = M456_1.(go [C456; A456 5; B456] (function C456 -> 0 | A456 n -> n + 1 | B456 -> 2) [C456, C456; C456, A456 2; A456 1, C456; A456 1, A456 2; A456 1, B456; B456, A456 2; B456, B456])
let () = print_newline ()

module M457_0 = struct type t = A457 | B457 | C457 end
module M457_1 = struct type t = C457 | A457 of int | B457 of int end
let () = M457_0.(go [A457; B457; C457] (function A457 -> 0 | B457 -> 1 | C457 -> 2) [A457, A457; A457, B457; A457, C457; B457, A457; B457, B457; B457, C457; C457, A457; C457, B457; C457, C457])
let () = M457_1.(go [C457; A457 5; B457 5] (function C457 -> 0 | A457 n -> n + 1 | B457 n -> n + 2) [C457, C457; C457, A457 2; C457, B457 2; A457 1, C457; A457 1, A457 2; A457 1, B457 2; B457 1, C457; B457 1, A457 2; B457 1, B457 2])
let () = print_newline ()

module M458_0 = struct type t = A458 | B458 | C458 end
module M458_1 = struct type t = C458 of int | A458 | B458 end
let () = M458_0.(go [A458; B458; C458] (function A458 -> 0 | B458 -> 1 | C458 -> 2) [A458, A458; A458, B458; A458, C458; B458, A458; B458, B458; B458, C458; C458, A458; C458, B458; C458, C458])
let () = M458_1.(go [C458 5; A458; B458] (function C458 n -> n + 0 | A458 -> 1 | B458 -> 2) [C458 1, C458 2; C458 1, A458; C458 1, B458; A458, C458 2; A458, A458; A458, B458; B458, C458 2; B458, A458; B458, B458])
let () = print_newline ()

module M459_0 = struct type t = A459 | B459 | C459 end
module M459_1 = struct type t = C459 of int | A459 | B459 of int end
let () = M459_0.(go [A459; B459; C459] (function A459 -> 0 | B459 -> 1 | C459 -> 2) [A459, A459; A459, B459; A459, C459; B459, A459; B459, B459; B459, C459; C459, A459; C459, B459; C459, C459])
let () = M459_1.(go [C459 5; A459; B459 5] (function C459 n -> n + 0 | A459 -> 1 | B459 n -> n + 2) [C459 1, C459 2; C459 1, A459; C459 1, B459 2; A459, C459 2; A459, A459; A459, B459 2; B459 1, C459 2; B459 1, A459; B459 1, B459 2])
let () = print_newline ()

module M460_0 = struct type t = A460 | B460 | C460 end
module M460_1 = struct type t = C460 of int | A460 of int | B460 end
let () = M460_0.(go [A460; B460; C460] (function A460 -> 0 | B460 -> 1 | C460 -> 2) [A460, A460; A460, B460; A460, C460; B460, A460; B460, B460; B460, C460; C460, A460; C460, B460; C460, C460])
let () = M460_1.(go [C460 5; A460 5; B460] (function C460 n -> n + 0 | A460 n -> n + 1 | B460 -> 2) [C460 1, C460 2; C460 1, A460 2; C460 1, B460; A460 1, C460 2; A460 1, A460 2; A460 1, B460; B460, C460 2; B460, A460 2; B460, B460])
let () = print_newline ()

module M461_0 = struct type t = A461 | B461 | C461 end
module M461_1 = struct type t = C461 of int | A461 of int | B461 of int end
let () = M461_0.(go [A461; B461; C461] (function A461 -> 0 | B461 -> 1 | C461 -> 2) [A461, A461; A461, B461; A461, C461; B461, A461; B461, B461; B461, C461; C461, A461; C461, B461; C461, C461])
let () = M461_1.(go [C461 5; A461 5; B461 5] (function C461 n -> n + 0 | A461 n -> n + 1 | B461 n -> n + 2) [C461 1, C461 2; C461 1, A461 2; C461 1, B461 2; A461 1, C461 2; A461 1, A461 2; A461 1, B461 2; B461 1, C461 2; B461 1, A461 2; B461 1, B461 2])
let () = print_newline ()

module M462_0 = struct type t = A462 | B462 | C462 end
module M462_1 = struct type t = C462 | B462 | A462 end
let () = M462_0.(go [A462; B462; C462] (function A462 -> 0 | B462 -> 1 | C462 -> 2) [A462, A462; B462, B462; C462, C462])
let () = M462_1.(go [C462; B462; A462] (function C462 -> 0 | B462 -> 1 | A462 -> 2) [C462, C462; B462, B462; A462, A462])
let () = print_newline ()

module M463_0 = struct type t = A463 | B463 | C463 end
module M463_1 = struct type t = C463 | B463 | A463 of int end
let () = M463_0.(go [A463; B463; C463] (function A463 -> 0 | B463 -> 1 | C463 -> 2) [A463, A463; A463, B463; A463, C463; B463, A463; B463, B463; C463, A463; C463, C463])
let () = M463_1.(go [C463; B463; A463 5] (function C463 -> 0 | B463 -> 1 | A463 n -> n + 2) [C463, C463; C463, A463 2; B463, B463; B463, A463 2; A463 1, C463; A463 1, B463; A463 1, A463 2])
let () = print_newline ()

module M464_0 = struct type t = A464 | B464 | C464 end
module M464_1 = struct type t = C464 | B464 of int | A464 end
let () = M464_0.(go [A464; B464; C464] (function A464 -> 0 | B464 -> 1 | C464 -> 2) [A464, A464; A464, B464; B464, A464; B464, B464; B464, C464; C464, B464; C464, C464])
let () = M464_1.(go [C464; B464 5; A464] (function C464 -> 0 | B464 n -> n + 1 | A464 -> 2) [C464, C464; C464, B464 2; B464 1, C464; B464 1, B464 2; B464 1, A464; A464, B464 2; A464, A464])
let () = print_newline ()

module M465_0 = struct type t = A465 | B465 | C465 end
module M465_1 = struct type t = C465 | B465 of int | A465 of int end
let () = M465_0.(go [A465; B465; C465] (function A465 -> 0 | B465 -> 1 | C465 -> 2) [A465, A465; A465, B465; A465, C465; B465, A465; B465, B465; B465, C465; C465, A465; C465, B465; C465, C465])
let () = M465_1.(go [C465; B465 5; A465 5] (function C465 -> 0 | B465 n -> n + 1 | A465 n -> n + 2) [C465, C465; C465, B465 2; C465, A465 2; B465 1, C465; B465 1, B465 2; B465 1, A465 2; A465 1, C465; A465 1, B465 2; A465 1, A465 2])
let () = print_newline ()

module M466_0 = struct type t = A466 | B466 | C466 end
module M466_1 = struct type t = C466 of int | B466 | A466 end
let () = M466_0.(go [A466; B466; C466] (function A466 -> 0 | B466 -> 1 | C466 -> 2) [A466, A466; A466, C466; B466, B466; B466, C466; C466, A466; C466, B466; C466, C466])
let () = M466_1.(go [C466 5; B466; A466] (function C466 n -> n + 0 | B466 -> 1 | A466 -> 2) [C466 1, C466 2; C466 1, B466; C466 1, A466; B466, C466 2; B466, B466; A466, C466 2; A466, A466])
let () = print_newline ()

module M467_0 = struct type t = A467 | B467 | C467 end
module M467_1 = struct type t = C467 of int | B467 | A467 of int end
let () = M467_0.(go [A467; B467; C467] (function A467 -> 0 | B467 -> 1 | C467 -> 2) [A467, A467; A467, B467; A467, C467; B467, A467; B467, B467; B467, C467; C467, A467; C467, B467; C467, C467])
let () = M467_1.(go [C467 5; B467; A467 5] (function C467 n -> n + 0 | B467 -> 1 | A467 n -> n + 2) [C467 1, C467 2; C467 1, B467; C467 1, A467 2; B467, C467 2; B467, B467; B467, A467 2; A467 1, C467 2; A467 1, B467; A467 1, A467 2])
let () = print_newline ()

module M468_0 = struct type t = A468 | B468 | C468 end
module M468_1 = struct type t = C468 of int | B468 of int | A468 end
let () = M468_0.(go [A468; B468; C468] (function A468 -> 0 | B468 -> 1 | C468 -> 2) [A468, A468; A468, B468; A468, C468; B468, A468; B468, B468; B468, C468; C468, A468; C468, B468; C468, C468])
let () = M468_1.(go [C468 5; B468 5; A468] (function C468 n -> n + 0 | B468 n -> n + 1 | A468 -> 2) [C468 1, C468 2; C468 1, B468 2; C468 1, A468; B468 1, C468 2; B468 1, B468 2; B468 1, A468; A468, C468 2; A468, B468 2; A468, A468])
let () = print_newline ()

module M469_0 = struct type t = A469 | B469 | C469 end
module M469_1 = struct type t = C469 of int | B469 of int | A469 of int end
let () = M469_0.(go [A469; B469; C469] (function A469 -> 0 | B469 -> 1 | C469 -> 2) [A469, A469; A469, B469; A469, C469; B469, A469; B469, B469; B469, C469; C469, A469; C469, B469; C469, C469])
let () = M469_1.(go [C469 5; B469 5; A469 5] (function C469 n -> n + 0 | B469 n -> n + 1 | A469 n -> n + 2) [C469 1, C469 2; C469 1, B469 2; C469 1, A469 2; B469 1, C469 2; B469 1, B469 2; B469 1, A469 2; A469 1, C469 2; A469 1, B469 2; A469 1, A469 2])
let () = print_newline ()

module M470_0 = struct type t = A470 | B470 | C470 of int end
module M470_1 = struct type t = A470 end
let () = M470_0.(go [A470; B470; C470 5] (function A470 -> 0 | B470 -> 1 | C470 n -> n + 2) [A470, A470; A470, B470; A470, C470 2; B470, A470; B470, B470; B470, C470 2; C470 1, A470; C470 1, B470; C470 1, C470 2])
let () = M470_1.(go [A470] (function A470 -> 0) [A470, A470])
let () = print_newline ()

module M471_0 = struct type t = A471 | B471 | C471 of int end
module M471_1 = struct type t = A471 of int end
let () = M471_0.(go [A471; B471; C471 5] (function A471 -> 0 | B471 -> 1 | C471 n -> n + 2) [A471, A471; A471, B471; A471, C471 2; B471, A471; B471, B471; B471, C471 2; C471 1, A471; C471 1, B471; C471 1, C471 2])
let () = M471_1.(go [A471 5] (function A471 n -> n + 0) [A471 1, A471 2])
let () = print_newline ()

module M472_0 = struct type t = A472 | B472 | C472 of int end
module M472_1 = struct type t = B472 end
let () = M472_0.(go [A472; B472; C472 5] (function A472 -> 0 | B472 -> 1 | C472 n -> n + 2) [A472, A472; A472, B472; A472, C472 2; B472, A472; B472, B472; B472, C472 2; C472 1, A472; C472 1, B472; C472 1, C472 2])
let () = M472_1.(go [B472] (function B472 -> 0) [B472, B472])
let () = print_newline ()

module M473_0 = struct type t = A473 | B473 | C473 of int end
module M473_1 = struct type t = B473 of int end
let () = M473_0.(go [A473; B473; C473 5] (function A473 -> 0 | B473 -> 1 | C473 n -> n + 2) [A473, A473; A473, B473; A473, C473 2; B473, A473; B473, B473; B473, C473 2; C473 1, A473; C473 1, B473; C473 1, C473 2])
let () = M473_1.(go [B473 5] (function B473 n -> n + 0) [B473 1, B473 2])
let () = print_newline ()

module M474_0 = struct type t = A474 | B474 | C474 of int end
module M474_1 = struct type t = C474 end
let () = M474_0.(go [A474; B474; C474 5] (function A474 -> 0 | B474 -> 1 | C474 n -> n + 2) [A474, A474; A474, B474; A474, C474 2; B474, A474; B474, B474; B474, C474 2; C474 1, A474; C474 1, B474; C474 1, C474 2])
let () = M474_1.(go [C474] (function C474 -> 0) [C474, C474])
let () = print_newline ()

module M475_0 = struct type t = A475 | B475 | C475 of int end
module M475_1 = struct type t = C475 of int end
let () = M475_0.(go [A475; B475; C475 5] (function A475 -> 0 | B475 -> 1 | C475 n -> n + 2) [A475, A475; A475, B475; A475, C475 2; B475, A475; B475, B475; B475, C475 2; C475 1, A475; C475 1, B475; C475 1, C475 2])
let () = M475_1.(go [C475 5] (function C475 n -> n + 0) [C475 1, C475 2])
let () = print_newline ()

module M476_0 = struct type t = A476 | B476 | C476 of int end
module M476_1 = struct type t = A476 | B476 end
let () = M476_0.(go [A476; B476; C476 5] (function A476 -> 0 | B476 -> 1 | C476 n -> n + 2) [A476, A476; A476, B476; A476, C476 2; B476, A476; B476, B476; B476, C476 2; C476 1, A476; C476 1, B476; C476 1, C476 2])
let () = M476_1.(go [A476; B476] (function A476 -> 0 | B476 -> 1) [A476, A476; A476, B476; B476, A476; B476, B476])
let () = print_newline ()

module M477_0 = struct type t = A477 | B477 | C477 of int end
module M477_1 = struct type t = A477 | B477 of int end
let () = M477_0.(go [A477; B477; C477 5] (function A477 -> 0 | B477 -> 1 | C477 n -> n + 2) [A477, A477; A477, B477; A477, C477 2; B477, A477; B477, B477; B477, C477 2; C477 1, A477; C477 1, B477; C477 1, C477 2])
let () = M477_1.(go [A477; B477 5] (function A477 -> 0 | B477 n -> n + 1) [A477, A477; A477, B477 2; B477 1, A477; B477 1, B477 2])
let () = print_newline ()

module M478_0 = struct type t = A478 | B478 | C478 of int end
module M478_1 = struct type t = A478 of int | B478 end
let () = M478_0.(go [A478; B478; C478 5] (function A478 -> 0 | B478 -> 1 | C478 n -> n + 2) [A478, A478; A478, B478; A478, C478 2; B478, A478; B478, B478; B478, C478 2; C478 1, A478; C478 1, B478; C478 1, C478 2])
let () = M478_1.(go [A478 5; B478] (function A478 n -> n + 0 | B478 -> 1) [A478 1, A478 2; A478 1, B478; B478, A478 2; B478, B478])
let () = print_newline ()

module M479_0 = struct type t = A479 | B479 | C479 of int end
module M479_1 = struct type t = A479 of int | B479 of int end
let () = M479_0.(go [A479; B479; C479 5] (function A479 -> 0 | B479 -> 1 | C479 n -> n + 2) [A479, A479; A479, B479; A479, C479 2; B479, A479; B479, B479; B479, C479 2; C479 1, A479; C479 1, B479; C479 1, C479 2])
let () = M479_1.(go [A479 5; B479 5] (function A479 n -> n + 0 | B479 n -> n + 1) [A479 1, A479 2; A479 1, B479 2; B479 1, A479 2; B479 1, B479 2])
let () = print_newline ()

module M480_0 = struct type t = A480 | B480 | C480 of int end
module M480_1 = struct type t = A480 | C480 end
let () = M480_0.(go [A480; B480; C480 5] (function A480 -> 0 | B480 -> 1 | C480 n -> n + 2) [A480, A480; A480, B480; A480, C480 2; B480, A480; B480, B480; B480, C480 2; C480 1, A480; C480 1, B480; C480 1, C480 2])
let () = M480_1.(go [A480; C480] (function A480 -> 0 | C480 -> 1) [A480, A480; A480, C480; C480, A480; C480, C480])
let () = print_newline ()

module M481_0 = struct type t = A481 | B481 | C481 of int end
module M481_1 = struct type t = A481 | C481 of int end
let () = M481_0.(go [A481; B481; C481 5] (function A481 -> 0 | B481 -> 1 | C481 n -> n + 2) [A481, A481; A481, B481; A481, C481 2; B481, A481; B481, B481; B481, C481 2; C481 1, A481; C481 1, B481; C481 1, C481 2])
let () = M481_1.(go [A481; C481 5] (function A481 -> 0 | C481 n -> n + 1) [A481, A481; A481, C481 2; C481 1, A481; C481 1, C481 2])
let () = print_newline ()

module M482_0 = struct type t = A482 | B482 | C482 of int end
module M482_1 = struct type t = A482 of int | C482 end
let () = M482_0.(go [A482; B482; C482 5] (function A482 -> 0 | B482 -> 1 | C482 n -> n + 2) [A482, A482; A482, B482; A482, C482 2; B482, A482; B482, B482; B482, C482 2; C482 1, A482; C482 1, B482; C482 1, C482 2])
let () = M482_1.(go [A482 5; C482] (function A482 n -> n + 0 | C482 -> 1) [A482 1, A482 2; A482 1, C482; C482, A482 2; C482, C482])
let () = print_newline ()

module M483_0 = struct type t = A483 | B483 | C483 of int end
module M483_1 = struct type t = A483 of int | C483 of int end
let () = M483_0.(go [A483; B483; C483 5] (function A483 -> 0 | B483 -> 1 | C483 n -> n + 2) [A483, A483; A483, B483; A483, C483 2; B483, A483; B483, B483; B483, C483 2; C483 1, A483; C483 1, B483; C483 1, C483 2])
let () = M483_1.(go [A483 5; C483 5] (function A483 n -> n + 0 | C483 n -> n + 1) [A483 1, A483 2; A483 1, C483 2; C483 1, A483 2; C483 1, C483 2])
let () = print_newline ()

module M484_0 = struct type t = A484 | B484 | C484 of int end
module M484_1 = struct type t = B484 | A484 end
let () = M484_0.(go [A484; B484; C484 5] (function A484 -> 0 | B484 -> 1 | C484 n -> n + 2) [A484, A484; A484, C484 2; B484, B484; B484, C484 2; C484 1, A484; C484 1, B484; C484 1, C484 2])
let () = M484_1.(go [B484; A484] (function B484 -> 0 | A484 -> 1) [B484, B484; A484, A484])
let () = print_newline ()

module M485_0 = struct type t = A485 | B485 | C485 of int end
module M485_1 = struct type t = B485 | A485 of int end
let () = M485_0.(go [A485; B485; C485 5] (function A485 -> 0 | B485 -> 1 | C485 n -> n + 2) [A485, A485; A485, B485; A485, C485 2; B485, A485; B485, B485; B485, C485 2; C485 1, A485; C485 1, B485; C485 1, C485 2])
let () = M485_1.(go [B485; A485 5] (function B485 -> 0 | A485 n -> n + 1) [B485, B485; B485, A485 2; A485 1, B485; A485 1, A485 2])
let () = print_newline ()

module M486_0 = struct type t = A486 | B486 | C486 of int end
module M486_1 = struct type t = B486 of int | A486 end
let () = M486_0.(go [A486; B486; C486 5] (function A486 -> 0 | B486 -> 1 | C486 n -> n + 2) [A486, A486; A486, B486; A486, C486 2; B486, A486; B486, B486; B486, C486 2; C486 1, A486; C486 1, B486; C486 1, C486 2])
let () = M486_1.(go [B486 5; A486] (function B486 n -> n + 0 | A486 -> 1) [B486 1, B486 2; B486 1, A486; A486, B486 2; A486, A486])
let () = print_newline ()

module M487_0 = struct type t = A487 | B487 | C487 of int end
module M487_1 = struct type t = B487 of int | A487 of int end
let () = M487_0.(go [A487; B487; C487 5] (function A487 -> 0 | B487 -> 1 | C487 n -> n + 2) [A487, A487; A487, B487; A487, C487 2; B487, A487; B487, B487; B487, C487 2; C487 1, A487; C487 1, B487; C487 1, C487 2])
let () = M487_1.(go [B487 5; A487 5] (function B487 n -> n + 0 | A487 n -> n + 1) [B487 1, B487 2; B487 1, A487 2; A487 1, B487 2; A487 1, A487 2])
let () = print_newline ()

module M488_0 = struct type t = A488 | B488 | C488 of int end
module M488_1 = struct type t = B488 | C488 end
let () = M488_0.(go [A488; B488; C488 5] (function A488 -> 0 | B488 -> 1 | C488 n -> n + 2) [A488, A488; A488, B488; A488, C488 2; B488, A488; B488, B488; B488, C488 2; C488 1, A488; C488 1, B488; C488 1, C488 2])
let () = M488_1.(go [B488; C488] (function B488 -> 0 | C488 -> 1) [B488, B488; B488, C488; C488, B488; C488, C488])
let () = print_newline ()

module M489_0 = struct type t = A489 | B489 | C489 of int end
module M489_1 = struct type t = B489 | C489 of int end
let () = M489_0.(go [A489; B489; C489 5] (function A489 -> 0 | B489 -> 1 | C489 n -> n + 2) [A489, A489; A489, B489; A489, C489 2; B489, A489; B489, B489; B489, C489 2; C489 1, A489; C489 1, B489; C489 1, C489 2])
let () = M489_1.(go [B489; C489 5] (function B489 -> 0 | C489 n -> n + 1) [B489, B489; B489, C489 2; C489 1, B489; C489 1, C489 2])
let () = print_newline ()

module M490_0 = struct type t = A490 | B490 | C490 of int end
module M490_1 = struct type t = B490 of int | C490 end
let () = M490_0.(go [A490; B490; C490 5] (function A490 -> 0 | B490 -> 1 | C490 n -> n + 2) [A490, A490; A490, B490; A490, C490 2; B490, A490; B490, B490; B490, C490 2; C490 1, A490; C490 1, B490; C490 1, C490 2])
let () = M490_1.(go [B490 5; C490] (function B490 n -> n + 0 | C490 -> 1) [B490 1, B490 2; B490 1, C490; C490, B490 2; C490, C490])
let () = print_newline ()

module M491_0 = struct type t = A491 | B491 | C491 of int end
module M491_1 = struct type t = B491 of int | C491 of int end
let () = M491_0.(go [A491; B491; C491 5] (function A491 -> 0 | B491 -> 1 | C491 n -> n + 2) [A491, A491; A491, B491; A491, C491 2; B491, A491; B491, B491; B491, C491 2; C491 1, A491; C491 1, B491; C491 1, C491 2])
let () = M491_1.(go [B491 5; C491 5] (function B491 n -> n + 0 | C491 n -> n + 1) [B491 1, B491 2; B491 1, C491 2; C491 1, B491 2; C491 1, C491 2])
let () = print_newline ()

module M492_0 = struct type t = A492 | B492 | C492 of int end
module M492_1 = struct type t = C492 | A492 end
let () = M492_0.(go [A492; B492; C492 5] (function A492 -> 0 | B492 -> 1 | C492 n -> n + 2) [A492, A492; A492, B492; A492, C492 2; B492, A492; B492, B492; B492, C492 2; C492 1, A492; C492 1, B492; C492 1, C492 2])
let () = M492_1.(go [C492; A492] (function C492 -> 0 | A492 -> 1) [C492, C492; C492, A492; A492, C492; A492, A492])
let () = print_newline ()

module M493_0 = struct type t = A493 | B493 | C493 of int end
module M493_1 = struct type t = C493 | A493 of int end
let () = M493_0.(go [A493; B493; C493 5] (function A493 -> 0 | B493 -> 1 | C493 n -> n + 2) [A493, A493; A493, B493; A493, C493 2; B493, A493; B493, B493; B493, C493 2; C493 1, A493; C493 1, B493; C493 1, C493 2])
let () = M493_1.(go [C493; A493 5] (function C493 -> 0 | A493 n -> n + 1) [C493, C493; C493, A493 2; A493 1, C493; A493 1, A493 2])
let () = print_newline ()

module M494_0 = struct type t = A494 | B494 | C494 of int end
module M494_1 = struct type t = C494 of int | A494 end
let () = M494_0.(go [A494; B494; C494 5] (function A494 -> 0 | B494 -> 1 | C494 n -> n + 2) [A494, A494; A494, B494; A494, C494 2; B494, A494; B494, B494; B494, C494 2; C494 1, A494; C494 1, B494; C494 1, C494 2])
let () = M494_1.(go [C494 5; A494] (function C494 n -> n + 0 | A494 -> 1) [C494 1, C494 2; C494 1, A494; A494, C494 2; A494, A494])
let () = print_newline ()

module M495_0 = struct type t = A495 | B495 | C495 of int end
module M495_1 = struct type t = C495 of int | A495 of int end
let () = M495_0.(go [A495; B495; C495 5] (function A495 -> 0 | B495 -> 1 | C495 n -> n + 2) [A495, A495; A495, B495; A495, C495 2; B495, A495; B495, B495; B495, C495 2; C495 1, A495; C495 1, B495; C495 1, C495 2])
let () = M495_1.(go [C495 5; A495 5] (function C495 n -> n + 0 | A495 n -> n + 1) [C495 1, C495 2; C495 1, A495 2; A495 1, C495 2; A495 1, A495 2])
let () = print_newline ()

module M496_0 = struct type t = A496 | B496 | C496 of int end
module M496_1 = struct type t = C496 | B496 end
let () = M496_0.(go [A496; B496; C496 5] (function A496 -> 0 | B496 -> 1 | C496 n -> n + 2) [A496, A496; A496, B496; A496, C496 2; B496, A496; B496, B496; B496, C496 2; C496 1, A496; C496 1, B496; C496 1, C496 2])
let () = M496_1.(go [C496; B496] (function C496 -> 0 | B496 -> 1) [C496, C496; C496, B496; B496, C496; B496, B496])
let () = print_newline ()

module M497_0 = struct type t = A497 | B497 | C497 of int end
module M497_1 = struct type t = C497 | B497 of int end
let () = M497_0.(go [A497; B497; C497 5] (function A497 -> 0 | B497 -> 1 | C497 n -> n + 2) [A497, A497; A497, B497; A497, C497 2; B497, A497; B497, B497; B497, C497 2; C497 1, A497; C497 1, B497; C497 1, C497 2])
let () = M497_1.(go [C497; B497 5] (function C497 -> 0 | B497 n -> n + 1) [C497, C497; C497, B497 2; B497 1, C497; B497 1, B497 2])
let () = print_newline ()

module M498_0 = struct type t = A498 | B498 | C498 of int end
module M498_1 = struct type t = C498 of int | B498 end
let () = M498_0.(go [A498; B498; C498 5] (function A498 -> 0 | B498 -> 1 | C498 n -> n + 2) [A498, A498; A498, B498; A498, C498 2; B498, A498; B498, B498; B498, C498 2; C498 1, A498; C498 1, B498; C498 1, C498 2])
let () = M498_1.(go [C498 5; B498] (function C498 n -> n + 0 | B498 -> 1) [C498 1, C498 2; C498 1, B498; B498, C498 2; B498, B498])
let () = print_newline ()

module M499_0 = struct type t = A499 | B499 | C499 of int end
module M499_1 = struct type t = C499 of int | B499 of int end
let () = M499_0.(go [A499; B499; C499 5] (function A499 -> 0 | B499 -> 1 | C499 n -> n + 2) [A499, A499; A499, B499; A499, C499 2; B499, A499; B499, B499; B499, C499 2; C499 1, A499; C499 1, B499; C499 1, C499 2])
let () = M499_1.(go [C499 5; B499 5] (function C499 n -> n + 0 | B499 n -> n + 1) [C499 1, C499 2; C499 1, B499 2; B499 1, C499 2; B499 1, B499 2])
let () = print_newline ()

module M500_0 = struct type t = A500 | B500 | C500 of int end
module M500_1 = struct type t = A500 | B500 | C500 end
let () = M500_0.(go [A500; B500; C500 5] (function A500 -> 0 | B500 -> 1 | C500 n -> n + 2) [A500, A500; A500, B500; A500, C500 2; B500, A500; B500, B500; B500, C500 2; C500 1, A500; C500 1, B500; C500 1, C500 2])
let () = M500_1.(go [A500; B500; C500] (function A500 -> 0 | B500 -> 1 | C500 -> 2) [A500, A500; A500, B500; A500, C500; B500, A500; B500, B500; B500, C500; C500, A500; C500, B500; C500, C500])
let () = print_newline ()

module M501_0 = struct type t = A501 | B501 | C501 of int end
module M501_1 = struct type t = A501 | B501 | C501 of int end
let () = M501_0.(go [A501; B501; C501 5] (function A501 -> 0 | B501 -> 1 | C501 n -> n + 2) [A501, A501; A501, B501; A501, C501 2; B501, A501; B501, B501; B501, C501 2; C501 1, A501; C501 1, B501; C501 1, C501 2])
let () = M501_1.(go [A501; B501; C501 5] (function A501 -> 0 | B501 -> 1 | C501 n -> n + 2) [A501, A501; A501, B501; A501, C501 2; B501, A501; B501, B501; B501, C501 2; C501 1, A501; C501 1, B501; C501 1, C501 2])
let () = print_newline ()

module M502_0 = struct type t = A502 | B502 | C502 of int end
module M502_1 = struct type t = A502 | B502 of int | C502 end
let () = M502_0.(go [A502; B502; C502 5] (function A502 -> 0 | B502 -> 1 | C502 n -> n + 2) [A502, A502; A502, B502; A502, C502 2; B502, A502; B502, B502; B502, C502 2; C502 1, A502; C502 1, B502; C502 1, C502 2])
let () = M502_1.(go [A502; B502 5; C502] (function A502 -> 0 | B502 n -> n + 1 | C502 -> 2) [A502, A502; A502, B502 2; A502, C502; B502 1, A502; B502 1, B502 2; B502 1, C502; C502, A502; C502, B502 2; C502, C502])
let () = print_newline ()

module M503_0 = struct type t = A503 | B503 | C503 of int end
module M503_1 = struct type t = A503 | B503 of int | C503 of int end
let () = M503_0.(go [A503; B503; C503 5] (function A503 -> 0 | B503 -> 1 | C503 n -> n + 2) [A503, A503; A503, B503; A503, C503 2; B503, A503; B503, B503; B503, C503 2; C503 1, A503; C503 1, B503; C503 1, C503 2])
let () = M503_1.(go [A503; B503 5; C503 5] (function A503 -> 0 | B503 n -> n + 1 | C503 n -> n + 2) [A503, A503; A503, B503 2; A503, C503 2; B503 1, A503; B503 1, B503 2; B503 1, C503 2; C503 1, A503; C503 1, B503 2; C503 1, C503 2])
let () = print_newline ()

module M504_0 = struct type t = A504 | B504 | C504 of int end
module M504_1 = struct type t = A504 of int | B504 | C504 end
let () = M504_0.(go [A504; B504; C504 5] (function A504 -> 0 | B504 -> 1 | C504 n -> n + 2) [A504, A504; A504, B504; A504, C504 2; B504, A504; B504, B504; B504, C504 2; C504 1, A504; C504 1, B504; C504 1, C504 2])
let () = M504_1.(go [A504 5; B504; C504] (function A504 n -> n + 0 | B504 -> 1 | C504 -> 2) [A504 1, A504 2; A504 1, B504; A504 1, C504; B504, A504 2; B504, B504; B504, C504; C504, A504 2; C504, B504; C504, C504])
let () = print_newline ()

module M505_0 = struct type t = A505 | B505 | C505 of int end
module M505_1 = struct type t = A505 of int | B505 | C505 of int end
let () = M505_0.(go [A505; B505; C505 5] (function A505 -> 0 | B505 -> 1 | C505 n -> n + 2) [A505, A505; A505, B505; A505, C505 2; B505, A505; B505, B505; B505, C505 2; C505 1, A505; C505 1, B505; C505 1, C505 2])
let () = M505_1.(go [A505 5; B505; C505 5] (function A505 n -> n + 0 | B505 -> 1 | C505 n -> n + 2) [A505 1, A505 2; A505 1, B505; A505 1, C505 2; B505, A505 2; B505, B505; B505, C505 2; C505 1, A505 2; C505 1, B505; C505 1, C505 2])
let () = print_newline ()

module M506_0 = struct type t = A506 | B506 | C506 of int end
module M506_1 = struct type t = A506 of int | B506 of int | C506 end
let () = M506_0.(go [A506; B506; C506 5] (function A506 -> 0 | B506 -> 1 | C506 n -> n + 2) [A506, A506; A506, B506; A506, C506 2; B506, A506; B506, B506; B506, C506 2; C506 1, A506; C506 1, B506; C506 1, C506 2])
let () = M506_1.(go [A506 5; B506 5; C506] (function A506 n -> n + 0 | B506 n -> n + 1 | C506 -> 2) [A506 1, A506 2; A506 1, B506 2; A506 1, C506; B506 1, A506 2; B506 1, B506 2; B506 1, C506; C506, A506 2; C506, B506 2; C506, C506])
let () = print_newline ()

module M507_0 = struct type t = A507 | B507 | C507 of int end
module M507_1 = struct type t = A507 of int | B507 of int | C507 of int end
let () = M507_0.(go [A507; B507; C507 5] (function A507 -> 0 | B507 -> 1 | C507 n -> n + 2) [A507, A507; A507, B507; A507, C507 2; B507, A507; B507, B507; B507, C507 2; C507 1, A507; C507 1, B507; C507 1, C507 2])
let () = M507_1.(go [A507 5; B507 5; C507 5] (function A507 n -> n + 0 | B507 n -> n + 1 | C507 n -> n + 2) [A507 1, A507 2; A507 1, B507 2; A507 1, C507 2; B507 1, A507 2; B507 1, B507 2; B507 1, C507 2; C507 1, A507 2; C507 1, B507 2; C507 1, C507 2])
let () = print_newline ()

module M508_0 = struct type t = A508 | B508 | C508 of int end
module M508_1 = struct type t = A508 | C508 | B508 end
let () = M508_0.(go [A508; B508; C508 5] (function A508 -> 0 | B508 -> 1 | C508 n -> n + 2) [A508, A508; A508, B508; A508, C508 2; B508, A508; B508, B508; B508, C508 2; C508 1, A508; C508 1, B508; C508 1, C508 2])
let () = M508_1.(go [A508; C508; B508] (function A508 -> 0 | C508 -> 1 | B508 -> 2) [A508, A508; A508, C508; A508, B508; C508, A508; C508, C508; C508, B508; B508, A508; B508, C508; B508, B508])
let () = print_newline ()

module M509_0 = struct type t = A509 | B509 | C509 of int end
module M509_1 = struct type t = A509 | C509 | B509 of int end
let () = M509_0.(go [A509; B509; C509 5] (function A509 -> 0 | B509 -> 1 | C509 n -> n + 2) [A509, A509; A509, B509; A509, C509 2; B509, A509; B509, B509; B509, C509 2; C509 1, A509; C509 1, B509; C509 1, C509 2])
let () = M509_1.(go [A509; C509; B509 5] (function A509 -> 0 | C509 -> 1 | B509 n -> n + 2) [A509, A509; A509, C509; A509, B509 2; C509, A509; C509, C509; C509, B509 2; B509 1, A509; B509 1, C509; B509 1, B509 2])
let () = print_newline ()

module M510_0 = struct type t = A510 | B510 | C510 of int end
module M510_1 = struct type t = A510 | C510 of int | B510 end
let () = M510_0.(go [A510; B510; C510 5] (function A510 -> 0 | B510 -> 1 | C510 n -> n + 2) [A510, A510; A510, B510; A510, C510 2; B510, A510; B510, B510; B510, C510 2; C510 1, A510; C510 1, B510; C510 1, C510 2])
let () = M510_1.(go [A510; C510 5; B510] (function A510 -> 0 | C510 n -> n + 1 | B510 -> 2) [A510, A510; A510, C510 2; A510, B510; C510 1, A510; C510 1, C510 2; C510 1, B510; B510, A510; B510, C510 2; B510, B510])
let () = print_newline ()

module M511_0 = struct type t = A511 | B511 | C511 of int end
module M511_1 = struct type t = A511 | C511 of int | B511 of int end
let () = M511_0.(go [A511; B511; C511 5] (function A511 -> 0 | B511 -> 1 | C511 n -> n + 2) [A511, A511; A511, B511; A511, C511 2; B511, A511; B511, B511; B511, C511 2; C511 1, A511; C511 1, B511; C511 1, C511 2])
let () = M511_1.(go [A511; C511 5; B511 5] (function A511 -> 0 | C511 n -> n + 1 | B511 n -> n + 2) [A511, A511; A511, C511 2; A511, B511 2; C511 1, A511; C511 1, C511 2; C511 1, B511 2; B511 1, A511; B511 1, C511 2; B511 1, B511 2])
let () = print_newline ()

module M512_0 = struct type t = A512 | B512 | C512 of int end
module M512_1 = struct type t = A512 of int | C512 | B512 end
let () = M512_0.(go [A512; B512; C512 5] (function A512 -> 0 | B512 -> 1 | C512 n -> n + 2) [A512, A512; A512, B512; A512, C512 2; B512, A512; B512, B512; B512, C512 2; C512 1, A512; C512 1, B512; C512 1, C512 2])
let () = M512_1.(go [A512 5; C512; B512] (function A512 n -> n + 0 | C512 -> 1 | B512 -> 2) [A512 1, A512 2; A512 1, C512; A512 1, B512; C512, A512 2; C512, C512; C512, B512; B512, A512 2; B512, C512; B512, B512])
let () = print_newline ()

module M513_0 = struct type t = A513 | B513 | C513 of int end
module M513_1 = struct type t = A513 of int | C513 | B513 of int end
let () = M513_0.(go [A513; B513; C513 5] (function A513 -> 0 | B513 -> 1 | C513 n -> n + 2) [A513, A513; A513, B513; A513, C513 2; B513, A513; B513, B513; B513, C513 2; C513 1, A513; C513 1, B513; C513 1, C513 2])
let () = M513_1.(go [A513 5; C513; B513 5] (function A513 n -> n + 0 | C513 -> 1 | B513 n -> n + 2) [A513 1, A513 2; A513 1, C513; A513 1, B513 2; C513, A513 2; C513, C513; C513, B513 2; B513 1, A513 2; B513 1, C513; B513 1, B513 2])
let () = print_newline ()

module M514_0 = struct type t = A514 | B514 | C514 of int end
module M514_1 = struct type t = A514 of int | C514 of int | B514 end
let () = M514_0.(go [A514; B514; C514 5] (function A514 -> 0 | B514 -> 1 | C514 n -> n + 2) [A514, A514; A514, B514; A514, C514 2; B514, A514; B514, B514; B514, C514 2; C514 1, A514; C514 1, B514; C514 1, C514 2])
let () = M514_1.(go [A514 5; C514 5; B514] (function A514 n -> n + 0 | C514 n -> n + 1 | B514 -> 2) [A514 1, A514 2; A514 1, C514 2; A514 1, B514; C514 1, A514 2; C514 1, C514 2; C514 1, B514; B514, A514 2; B514, C514 2; B514, B514])
let () = print_newline ()

module M515_0 = struct type t = A515 | B515 | C515 of int end
module M515_1 = struct type t = A515 of int | C515 of int | B515 of int end
let () = M515_0.(go [A515; B515; C515 5] (function A515 -> 0 | B515 -> 1 | C515 n -> n + 2) [A515, A515; A515, B515; A515, C515 2; B515, A515; B515, B515; B515, C515 2; C515 1, A515; C515 1, B515; C515 1, C515 2])
let () = M515_1.(go [A515 5; C515 5; B515 5] (function A515 n -> n + 0 | C515 n -> n + 1 | B515 n -> n + 2) [A515 1, A515 2; A515 1, C515 2; A515 1, B515 2; C515 1, A515 2; C515 1, C515 2; C515 1, B515 2; B515 1, A515 2; B515 1, C515 2; B515 1, B515 2])
let () = print_newline ()

module M516_0 = struct type t = A516 | B516 | C516 of int end
module M516_1 = struct type t = B516 | A516 | C516 end
let () = M516_0.(go [A516; B516; C516 5] (function A516 -> 0 | B516 -> 1 | C516 n -> n + 2) [A516, A516; A516, C516 2; B516, B516; B516, C516 2; C516 1, A516; C516 1, B516; C516 1, C516 2])
let () = M516_1.(go [B516; A516; C516] (function B516 -> 0 | A516 -> 1 | C516 -> 2) [B516, B516; B516, C516; A516, A516; A516, C516; C516, B516; C516, A516; C516, C516])
let () = print_newline ()

module M517_0 = struct type t = A517 | B517 | C517 of int end
module M517_1 = struct type t = B517 | A517 | C517 of int end
let () = M517_0.(go [A517; B517; C517 5] (function A517 -> 0 | B517 -> 1 | C517 n -> n + 2) [A517, A517; A517, C517 2; B517, B517; B517, C517 2; C517 1, A517; C517 1, B517; C517 1, C517 2])
let () = M517_1.(go [B517; A517; C517 5] (function B517 -> 0 | A517 -> 1 | C517 n -> n + 2) [B517, B517; B517, C517 2; A517, A517; A517, C517 2; C517 1, B517; C517 1, A517; C517 1, C517 2])
let () = print_newline ()

module M518_0 = struct type t = A518 | B518 | C518 of int end
module M518_1 = struct type t = B518 | A518 of int | C518 end
let () = M518_0.(go [A518; B518; C518 5] (function A518 -> 0 | B518 -> 1 | C518 n -> n + 2) [A518, A518; A518, B518; A518, C518 2; B518, A518; B518, B518; B518, C518 2; C518 1, A518; C518 1, B518; C518 1, C518 2])
let () = M518_1.(go [B518; A518 5; C518] (function B518 -> 0 | A518 n -> n + 1 | C518 -> 2) [B518, B518; B518, A518 2; B518, C518; A518 1, B518; A518 1, A518 2; A518 1, C518; C518, B518; C518, A518 2; C518, C518])
let () = print_newline ()

module M519_0 = struct type t = A519 | B519 | C519 of int end
module M519_1 = struct type t = B519 | A519 of int | C519 of int end
let () = M519_0.(go [A519; B519; C519 5] (function A519 -> 0 | B519 -> 1 | C519 n -> n + 2) [A519, A519; A519, B519; A519, C519 2; B519, A519; B519, B519; B519, C519 2; C519 1, A519; C519 1, B519; C519 1, C519 2])
let () = M519_1.(go [B519; A519 5; C519 5] (function B519 -> 0 | A519 n -> n + 1 | C519 n -> n + 2) [B519, B519; B519, A519 2; B519, C519 2; A519 1, B519; A519 1, A519 2; A519 1, C519 2; C519 1, B519; C519 1, A519 2; C519 1, C519 2])
let () = print_newline ()

module M520_0 = struct type t = A520 | B520 | C520 of int end
module M520_1 = struct type t = B520 of int | A520 | C520 end
let () = M520_0.(go [A520; B520; C520 5] (function A520 -> 0 | B520 -> 1 | C520 n -> n + 2) [A520, A520; A520, B520; A520, C520 2; B520, A520; B520, B520; B520, C520 2; C520 1, A520; C520 1, B520; C520 1, C520 2])
let () = M520_1.(go [B520 5; A520; C520] (function B520 n -> n + 0 | A520 -> 1 | C520 -> 2) [B520 1, B520 2; B520 1, A520; B520 1, C520; A520, B520 2; A520, A520; A520, C520; C520, B520 2; C520, A520; C520, C520])
let () = print_newline ()

module M521_0 = struct type t = A521 | B521 | C521 of int end
module M521_1 = struct type t = B521 of int | A521 | C521 of int end
let () = M521_0.(go [A521; B521; C521 5] (function A521 -> 0 | B521 -> 1 | C521 n -> n + 2) [A521, A521; A521, B521; A521, C521 2; B521, A521; B521, B521; B521, C521 2; C521 1, A521; C521 1, B521; C521 1, C521 2])
let () = M521_1.(go [B521 5; A521; C521 5] (function B521 n -> n + 0 | A521 -> 1 | C521 n -> n + 2) [B521 1, B521 2; B521 1, A521; B521 1, C521 2; A521, B521 2; A521, A521; A521, C521 2; C521 1, B521 2; C521 1, A521; C521 1, C521 2])
let () = print_newline ()

module M522_0 = struct type t = A522 | B522 | C522 of int end
module M522_1 = struct type t = B522 of int | A522 of int | C522 end
let () = M522_0.(go [A522; B522; C522 5] (function A522 -> 0 | B522 -> 1 | C522 n -> n + 2) [A522, A522; A522, B522; A522, C522 2; B522, A522; B522, B522; B522, C522 2; C522 1, A522; C522 1, B522; C522 1, C522 2])
let () = M522_1.(go [B522 5; A522 5; C522] (function B522 n -> n + 0 | A522 n -> n + 1 | C522 -> 2) [B522 1, B522 2; B522 1, A522 2; B522 1, C522; A522 1, B522 2; A522 1, A522 2; A522 1, C522; C522, B522 2; C522, A522 2; C522, C522])
let () = print_newline ()

module M523_0 = struct type t = A523 | B523 | C523 of int end
module M523_1 = struct type t = B523 of int | A523 of int | C523 of int end
let () = M523_0.(go [A523; B523; C523 5] (function A523 -> 0 | B523 -> 1 | C523 n -> n + 2) [A523, A523; A523, B523; A523, C523 2; B523, A523; B523, B523; B523, C523 2; C523 1, A523; C523 1, B523; C523 1, C523 2])
let () = M523_1.(go [B523 5; A523 5; C523 5] (function B523 n -> n + 0 | A523 n -> n + 1 | C523 n -> n + 2) [B523 1, B523 2; B523 1, A523 2; B523 1, C523 2; A523 1, B523 2; A523 1, A523 2; A523 1, C523 2; C523 1, B523 2; C523 1, A523 2; C523 1, C523 2])
let () = print_newline ()

module M524_0 = struct type t = A524 | B524 | C524 of int end
module M524_1 = struct type t = B524 | C524 | A524 end
let () = M524_0.(go [A524; B524; C524 5] (function A524 -> 0 | B524 -> 1 | C524 n -> n + 2) [A524, A524; A524, C524 2; B524, B524; B524, C524 2; C524 1, A524; C524 1, B524; C524 1, C524 2])
let () = M524_1.(go [B524; C524; A524] (function B524 -> 0 | C524 -> 1 | A524 -> 2) [B524, B524; B524, C524; C524, B524; C524, C524; C524, A524; A524, C524; A524, A524])
let () = print_newline ()

module M525_0 = struct type t = A525 | B525 | C525 of int end
module M525_1 = struct type t = B525 | C525 | A525 of int end
let () = M525_0.(go [A525; B525; C525 5] (function A525 -> 0 | B525 -> 1 | C525 n -> n + 2) [A525, A525; A525, B525; A525, C525 2; B525, A525; B525, B525; B525, C525 2; C525 1, A525; C525 1, B525; C525 1, C525 2])
let () = M525_1.(go [B525; C525; A525 5] (function B525 -> 0 | C525 -> 1 | A525 n -> n + 2) [B525, B525; B525, C525; B525, A525 2; C525, B525; C525, C525; C525, A525 2; A525 1, B525; A525 1, C525; A525 1, A525 2])
let () = print_newline ()

module M526_0 = struct type t = A526 | B526 | C526 of int end
module M526_1 = struct type t = B526 | C526 of int | A526 end
let () = M526_0.(go [A526; B526; C526 5] (function A526 -> 0 | B526 -> 1 | C526 n -> n + 2) [A526, A526; A526, C526 2; B526, B526; B526, C526 2; C526 1, A526; C526 1, B526; C526 1, C526 2])
let () = M526_1.(go [B526; C526 5; A526] (function B526 -> 0 | C526 n -> n + 1 | A526 -> 2) [B526, B526; B526, C526 2; C526 1, B526; C526 1, C526 2; C526 1, A526; A526, C526 2; A526, A526])
let () = print_newline ()

module M527_0 = struct type t = A527 | B527 | C527 of int end
module M527_1 = struct type t = B527 | C527 of int | A527 of int end
let () = M527_0.(go [A527; B527; C527 5] (function A527 -> 0 | B527 -> 1 | C527 n -> n + 2) [A527, A527; A527, B527; A527, C527 2; B527, A527; B527, B527; B527, C527 2; C527 1, A527; C527 1, B527; C527 1, C527 2])
let () = M527_1.(go [B527; C527 5; A527 5] (function B527 -> 0 | C527 n -> n + 1 | A527 n -> n + 2) [B527, B527; B527, C527 2; B527, A527 2; C527 1, B527; C527 1, C527 2; C527 1, A527 2; A527 1, B527; A527 1, C527 2; A527 1, A527 2])
let () = print_newline ()

module M528_0 = struct type t = A528 | B528 | C528 of int end
module M528_1 = struct type t = B528 of int | C528 | A528 end
let () = M528_0.(go [A528; B528; C528 5] (function A528 -> 0 | B528 -> 1 | C528 n -> n + 2) [A528, A528; A528, B528; A528, C528 2; B528, A528; B528, B528; B528, C528 2; C528 1, A528; C528 1, B528; C528 1, C528 2])
let () = M528_1.(go [B528 5; C528; A528] (function B528 n -> n + 0 | C528 -> 1 | A528 -> 2) [B528 1, B528 2; B528 1, C528; B528 1, A528; C528, B528 2; C528, C528; C528, A528; A528, B528 2; A528, C528; A528, A528])
let () = print_newline ()

module M529_0 = struct type t = A529 | B529 | C529 of int end
module M529_1 = struct type t = B529 of int | C529 | A529 of int end
let () = M529_0.(go [A529; B529; C529 5] (function A529 -> 0 | B529 -> 1 | C529 n -> n + 2) [A529, A529; A529, B529; A529, C529 2; B529, A529; B529, B529; B529, C529 2; C529 1, A529; C529 1, B529; C529 1, C529 2])
let () = M529_1.(go [B529 5; C529; A529 5] (function B529 n -> n + 0 | C529 -> 1 | A529 n -> n + 2) [B529 1, B529 2; B529 1, C529; B529 1, A529 2; C529, B529 2; C529, C529; C529, A529 2; A529 1, B529 2; A529 1, C529; A529 1, A529 2])
let () = print_newline ()

module M530_0 = struct type t = A530 | B530 | C530 of int end
module M530_1 = struct type t = B530 of int | C530 of int | A530 end
let () = M530_0.(go [A530; B530; C530 5] (function A530 -> 0 | B530 -> 1 | C530 n -> n + 2) [A530, A530; A530, B530; A530, C530 2; B530, A530; B530, B530; B530, C530 2; C530 1, A530; C530 1, B530; C530 1, C530 2])
let () = M530_1.(go [B530 5; C530 5; A530] (function B530 n -> n + 0 | C530 n -> n + 1 | A530 -> 2) [B530 1, B530 2; B530 1, C530 2; B530 1, A530; C530 1, B530 2; C530 1, C530 2; C530 1, A530; A530, B530 2; A530, C530 2; A530, A530])
let () = print_newline ()

module M531_0 = struct type t = A531 | B531 | C531 of int end
module M531_1 = struct type t = B531 of int | C531 of int | A531 of int end
let () = M531_0.(go [A531; B531; C531 5] (function A531 -> 0 | B531 -> 1 | C531 n -> n + 2) [A531, A531; A531, B531; A531, C531 2; B531, A531; B531, B531; B531, C531 2; C531 1, A531; C531 1, B531; C531 1, C531 2])
let () = M531_1.(go [B531 5; C531 5; A531 5] (function B531 n -> n + 0 | C531 n -> n + 1 | A531 n -> n + 2) [B531 1, B531 2; B531 1, C531 2; B531 1, A531 2; C531 1, B531 2; C531 1, C531 2; C531 1, A531 2; A531 1, B531 2; A531 1, C531 2; A531 1, A531 2])
let () = print_newline ()

module M532_0 = struct type t = A532 | B532 | C532 of int end
module M532_1 = struct type t = C532 | A532 | B532 end
let () = M532_0.(go [A532; B532; C532 5] (function A532 -> 0 | B532 -> 1 | C532 n -> n + 2) [A532, A532; A532, B532; A532, C532 2; B532, A532; B532, B532; B532, C532 2; C532 1, A532; C532 1, B532; C532 1, C532 2])
let () = M532_1.(go [C532; A532; B532] (function C532 -> 0 | A532 -> 1 | B532 -> 2) [C532, C532; C532, A532; C532, B532; A532, C532; A532, A532; A532, B532; B532, C532; B532, A532; B532, B532])
let () = print_newline ()

module M533_0 = struct type t = A533 | B533 | C533 of int end
module M533_1 = struct type t = C533 | A533 | B533 of int end
let () = M533_0.(go [A533; B533; C533 5] (function A533 -> 0 | B533 -> 1 | C533 n -> n + 2) [A533, A533; A533, B533; A533, C533 2; B533, A533; B533, B533; B533, C533 2; C533 1, A533; C533 1, B533; C533 1, C533 2])
let () = M533_1.(go [C533; A533; B533 5] (function C533 -> 0 | A533 -> 1 | B533 n -> n + 2) [C533, C533; C533, A533; C533, B533 2; A533, C533; A533, A533; A533, B533 2; B533 1, C533; B533 1, A533; B533 1, B533 2])
let () = print_newline ()

module M534_0 = struct type t = A534 | B534 | C534 of int end
module M534_1 = struct type t = C534 | A534 of int | B534 end
let () = M534_0.(go [A534; B534; C534 5] (function A534 -> 0 | B534 -> 1 | C534 n -> n + 2) [A534, A534; A534, B534; A534, C534 2; B534, A534; B534, B534; B534, C534 2; C534 1, A534; C534 1, B534; C534 1, C534 2])
let () = M534_1.(go [C534; A534 5; B534] (function C534 -> 0 | A534 n -> n + 1 | B534 -> 2) [C534, C534; C534, A534 2; C534, B534; A534 1, C534; A534 1, A534 2; A534 1, B534; B534, C534; B534, A534 2; B534, B534])
let () = print_newline ()

module M535_0 = struct type t = A535 | B535 | C535 of int end
module M535_1 = struct type t = C535 | A535 of int | B535 of int end
let () = M535_0.(go [A535; B535; C535 5] (function A535 -> 0 | B535 -> 1 | C535 n -> n + 2) [A535, A535; A535, B535; A535, C535 2; B535, A535; B535, B535; B535, C535 2; C535 1, A535; C535 1, B535; C535 1, C535 2])
let () = M535_1.(go [C535; A535 5; B535 5] (function C535 -> 0 | A535 n -> n + 1 | B535 n -> n + 2) [C535, C535; C535, A535 2; C535, B535 2; A535 1, C535; A535 1, A535 2; A535 1, B535 2; B535 1, C535; B535 1, A535 2; B535 1, B535 2])
let () = print_newline ()

module M536_0 = struct type t = A536 | B536 | C536 of int end
module M536_1 = struct type t = C536 of int | A536 | B536 end
let () = M536_0.(go [A536; B536; C536 5] (function A536 -> 0 | B536 -> 1 | C536 n -> n + 2) [A536, A536; A536, B536; A536, C536 2; B536, A536; B536, B536; B536, C536 2; C536 1, A536; C536 1, B536; C536 1, C536 2])
let () = M536_1.(go [C536 5; A536; B536] (function C536 n -> n + 0 | A536 -> 1 | B536 -> 2) [C536 1, C536 2; C536 1, A536; C536 1, B536; A536, C536 2; A536, A536; A536, B536; B536, C536 2; B536, A536; B536, B536])
let () = print_newline ()

module M537_0 = struct type t = A537 | B537 | C537 of int end
module M537_1 = struct type t = C537 of int | A537 | B537 of int end
let () = M537_0.(go [A537; B537; C537 5] (function A537 -> 0 | B537 -> 1 | C537 n -> n + 2) [A537, A537; A537, B537; A537, C537 2; B537, A537; B537, B537; B537, C537 2; C537 1, A537; C537 1, B537; C537 1, C537 2])
let () = M537_1.(go [C537 5; A537; B537 5] (function C537 n -> n + 0 | A537 -> 1 | B537 n -> n + 2) [C537 1, C537 2; C537 1, A537; C537 1, B537 2; A537, C537 2; A537, A537; A537, B537 2; B537 1, C537 2; B537 1, A537; B537 1, B537 2])
let () = print_newline ()

module M538_0 = struct type t = A538 | B538 | C538 of int end
module M538_1 = struct type t = C538 of int | A538 of int | B538 end
let () = M538_0.(go [A538; B538; C538 5] (function A538 -> 0 | B538 -> 1 | C538 n -> n + 2) [A538, A538; A538, B538; A538, C538 2; B538, A538; B538, B538; B538, C538 2; C538 1, A538; C538 1, B538; C538 1, C538 2])
let () = M538_1.(go [C538 5; A538 5; B538] (function C538 n -> n + 0 | A538 n -> n + 1 | B538 -> 2) [C538 1, C538 2; C538 1, A538 2; C538 1, B538; A538 1, C538 2; A538 1, A538 2; A538 1, B538; B538, C538 2; B538, A538 2; B538, B538])
let () = print_newline ()

module M539_0 = struct type t = A539 | B539 | C539 of int end
module M539_1 = struct type t = C539 of int | A539 of int | B539 of int end
let () = M539_0.(go [A539; B539; C539 5] (function A539 -> 0 | B539 -> 1 | C539 n -> n + 2) [A539, A539; A539, B539; A539, C539 2; B539, A539; B539, B539; B539, C539 2; C539 1, A539; C539 1, B539; C539 1, C539 2])
let () = M539_1.(go [C539 5; A539 5; B539 5] (function C539 n -> n + 0 | A539 n -> n + 1 | B539 n -> n + 2) [C539 1, C539 2; C539 1, A539 2; C539 1, B539 2; A539 1, C539 2; A539 1, A539 2; A539 1, B539 2; B539 1, C539 2; B539 1, A539 2; B539 1, B539 2])
let () = print_newline ()

module M540_0 = struct type t = A540 | B540 | C540 of int end
module M540_1 = struct type t = C540 | B540 | A540 end
let () = M540_0.(go [A540; B540; C540 5] (function A540 -> 0 | B540 -> 1 | C540 n -> n + 2) [A540, A540; A540, C540 2; B540, B540; B540, C540 2; C540 1, A540; C540 1, B540; C540 1, C540 2])
let () = M540_1.(go [C540; B540; A540] (function C540 -> 0 | B540 -> 1 | A540 -> 2) [C540, C540; C540, B540; C540, A540; B540, C540; B540, B540; A540, C540; A540, A540])
let () = print_newline ()

module M541_0 = struct type t = A541 | B541 | C541 of int end
module M541_1 = struct type t = C541 | B541 | A541 of int end
let () = M541_0.(go [A541; B541; C541 5] (function A541 -> 0 | B541 -> 1 | C541 n -> n + 2) [A541, A541; A541, B541; A541, C541 2; B541, A541; B541, B541; B541, C541 2; C541 1, A541; C541 1, B541; C541 1, C541 2])
let () = M541_1.(go [C541; B541; A541 5] (function C541 -> 0 | B541 -> 1 | A541 n -> n + 2) [C541, C541; C541, B541; C541, A541 2; B541, C541; B541, B541; B541, A541 2; A541 1, C541; A541 1, B541; A541 1, A541 2])
let () = print_newline ()

module M542_0 = struct type t = A542 | B542 | C542 of int end
module M542_1 = struct type t = C542 | B542 of int | A542 end
let () = M542_0.(go [A542; B542; C542 5] (function A542 -> 0 | B542 -> 1 | C542 n -> n + 2) [A542, A542; A542, B542; A542, C542 2; B542, A542; B542, B542; B542, C542 2; C542 1, A542; C542 1, B542; C542 1, C542 2])
let () = M542_1.(go [C542; B542 5; A542] (function C542 -> 0 | B542 n -> n + 1 | A542 -> 2) [C542, C542; C542, B542 2; C542, A542; B542 1, C542; B542 1, B542 2; B542 1, A542; A542, C542; A542, B542 2; A542, A542])
let () = print_newline ()

module M543_0 = struct type t = A543 | B543 | C543 of int end
module M543_1 = struct type t = C543 | B543 of int | A543 of int end
let () = M543_0.(go [A543; B543; C543 5] (function A543 -> 0 | B543 -> 1 | C543 n -> n + 2) [A543, A543; A543, B543; A543, C543 2; B543, A543; B543, B543; B543, C543 2; C543 1, A543; C543 1, B543; C543 1, C543 2])
let () = M543_1.(go [C543; B543 5; A543 5] (function C543 -> 0 | B543 n -> n + 1 | A543 n -> n + 2) [C543, C543; C543, B543 2; C543, A543 2; B543 1, C543; B543 1, B543 2; B543 1, A543 2; A543 1, C543; A543 1, B543 2; A543 1, A543 2])
let () = print_newline ()

module M544_0 = struct type t = A544 | B544 | C544 of int end
module M544_1 = struct type t = C544 of int | B544 | A544 end
let () = M544_0.(go [A544; B544; C544 5] (function A544 -> 0 | B544 -> 1 | C544 n -> n + 2) [A544, A544; A544, C544 2; B544, B544; B544, C544 2; C544 1, A544; C544 1, B544; C544 1, C544 2])
let () = M544_1.(go [C544 5; B544; A544] (function C544 n -> n + 0 | B544 -> 1 | A544 -> 2) [C544 1, C544 2; C544 1, B544; C544 1, A544; B544, C544 2; B544, B544; A544, C544 2; A544, A544])
let () = print_newline ()

module M545_0 = struct type t = A545 | B545 | C545 of int end
module M545_1 = struct type t = C545 of int | B545 | A545 of int end
let () = M545_0.(go [A545; B545; C545 5] (function A545 -> 0 | B545 -> 1 | C545 n -> n + 2) [A545, A545; A545, B545; A545, C545 2; B545, A545; B545, B545; B545, C545 2; C545 1, A545; C545 1, B545; C545 1, C545 2])
let () = M545_1.(go [C545 5; B545; A545 5] (function C545 n -> n + 0 | B545 -> 1 | A545 n -> n + 2) [C545 1, C545 2; C545 1, B545; C545 1, A545 2; B545, C545 2; B545, B545; B545, A545 2; A545 1, C545 2; A545 1, B545; A545 1, A545 2])
let () = print_newline ()

module M546_0 = struct type t = A546 | B546 | C546 of int end
module M546_1 = struct type t = C546 of int | B546 of int | A546 end
let () = M546_0.(go [A546; B546; C546 5] (function A546 -> 0 | B546 -> 1 | C546 n -> n + 2) [A546, A546; A546, B546; A546, C546 2; B546, A546; B546, B546; B546, C546 2; C546 1, A546; C546 1, B546; C546 1, C546 2])
let () = M546_1.(go [C546 5; B546 5; A546] (function C546 n -> n + 0 | B546 n -> n + 1 | A546 -> 2) [C546 1, C546 2; C546 1, B546 2; C546 1, A546; B546 1, C546 2; B546 1, B546 2; B546 1, A546; A546, C546 2; A546, B546 2; A546, A546])
let () = print_newline ()

module M547_0 = struct type t = A547 | B547 | C547 of int end
module M547_1 = struct type t = C547 of int | B547 of int | A547 of int end
let () = M547_0.(go [A547; B547; C547 5] (function A547 -> 0 | B547 -> 1 | C547 n -> n + 2) [A547, A547; A547, B547; A547, C547 2; B547, A547; B547, B547; B547, C547 2; C547 1, A547; C547 1, B547; C547 1, C547 2])
let () = M547_1.(go [C547 5; B547 5; A547 5] (function C547 n -> n + 0 | B547 n -> n + 1 | A547 n -> n + 2) [C547 1, C547 2; C547 1, B547 2; C547 1, A547 2; B547 1, C547 2; B547 1, B547 2; B547 1, A547 2; A547 1, C547 2; A547 1, B547 2; A547 1, A547 2])
let () = print_newline ()

module M548_0 = struct type t = A548 | B548 of int | C548 end
module M548_1 = struct type t = A548 end
let () = M548_0.(go [A548; B548 5; C548] (function A548 -> 0 | B548 n -> n + 1 | C548 -> 2) [A548, A548; A548, B548 2; A548, C548; B548 1, A548; B548 1, B548 2; B548 1, C548; C548, A548; C548, B548 2; C548, C548])
let () = M548_1.(go [A548] (function A548 -> 0) [A548, A548])
let () = print_newline ()

module M549_0 = struct type t = A549 | B549 of int | C549 end
module M549_1 = struct type t = A549 of int end
let () = M549_0.(go [A549; B549 5; C549] (function A549 -> 0 | B549 n -> n + 1 | C549 -> 2) [A549, A549; A549, B549 2; A549, C549; B549 1, A549; B549 1, B549 2; B549 1, C549; C549, A549; C549, B549 2; C549, C549])
let () = M549_1.(go [A549 5] (function A549 n -> n + 0) [A549 1, A549 2])
let () = print_newline ()

module M550_0 = struct type t = A550 | B550 of int | C550 end
module M550_1 = struct type t = B550 end
let () = M550_0.(go [A550; B550 5; C550] (function A550 -> 0 | B550 n -> n + 1 | C550 -> 2) [A550, A550; A550, B550 2; A550, C550; B550 1, A550; B550 1, B550 2; B550 1, C550; C550, A550; C550, B550 2; C550, C550])
let () = M550_1.(go [B550] (function B550 -> 0) [B550, B550])
let () = print_newline ()

module M551_0 = struct type t = A551 | B551 of int | C551 end
module M551_1 = struct type t = B551 of int end
let () = M551_0.(go [A551; B551 5; C551] (function A551 -> 0 | B551 n -> n + 1 | C551 -> 2) [A551, A551; A551, B551 2; A551, C551; B551 1, A551; B551 1, B551 2; B551 1, C551; C551, A551; C551, B551 2; C551, C551])
let () = M551_1.(go [B551 5] (function B551 n -> n + 0) [B551 1, B551 2])
let () = print_newline ()

module M552_0 = struct type t = A552 | B552 of int | C552 end
module M552_1 = struct type t = C552 end
let () = M552_0.(go [A552; B552 5; C552] (function A552 -> 0 | B552 n -> n + 1 | C552 -> 2) [A552, A552; A552, B552 2; A552, C552; B552 1, A552; B552 1, B552 2; B552 1, C552; C552, A552; C552, B552 2; C552, C552])
let () = M552_1.(go [C552] (function C552 -> 0) [C552, C552])
let () = print_newline ()

module M553_0 = struct type t = A553 | B553 of int | C553 end
module M553_1 = struct type t = C553 of int end
let () = M553_0.(go [A553; B553 5; C553] (function A553 -> 0 | B553 n -> n + 1 | C553 -> 2) [A553, A553; A553, B553 2; A553, C553; B553 1, A553; B553 1, B553 2; B553 1, C553; C553, A553; C553, B553 2; C553, C553])
let () = M553_1.(go [C553 5] (function C553 n -> n + 0) [C553 1, C553 2])
let () = print_newline ()

module M554_0 = struct type t = A554 | B554 of int | C554 end
module M554_1 = struct type t = A554 | B554 end
let () = M554_0.(go [A554; B554 5; C554] (function A554 -> 0 | B554 n -> n + 1 | C554 -> 2) [A554, A554; A554, B554 2; A554, C554; B554 1, A554; B554 1, B554 2; B554 1, C554; C554, A554; C554, B554 2; C554, C554])
let () = M554_1.(go [A554; B554] (function A554 -> 0 | B554 -> 1) [A554, A554; A554, B554; B554, A554; B554, B554])
let () = print_newline ()

module M555_0 = struct type t = A555 | B555 of int | C555 end
module M555_1 = struct type t = A555 | B555 of int end
let () = M555_0.(go [A555; B555 5; C555] (function A555 -> 0 | B555 n -> n + 1 | C555 -> 2) [A555, A555; A555, B555 2; A555, C555; B555 1, A555; B555 1, B555 2; B555 1, C555; C555, A555; C555, B555 2; C555, C555])
let () = M555_1.(go [A555; B555 5] (function A555 -> 0 | B555 n -> n + 1) [A555, A555; A555, B555 2; B555 1, A555; B555 1, B555 2])
let () = print_newline ()

module M556_0 = struct type t = A556 | B556 of int | C556 end
module M556_1 = struct type t = A556 of int | B556 end
let () = M556_0.(go [A556; B556 5; C556] (function A556 -> 0 | B556 n -> n + 1 | C556 -> 2) [A556, A556; A556, B556 2; A556, C556; B556 1, A556; B556 1, B556 2; B556 1, C556; C556, A556; C556, B556 2; C556, C556])
let () = M556_1.(go [A556 5; B556] (function A556 n -> n + 0 | B556 -> 1) [A556 1, A556 2; A556 1, B556; B556, A556 2; B556, B556])
let () = print_newline ()

module M557_0 = struct type t = A557 | B557 of int | C557 end
module M557_1 = struct type t = A557 of int | B557 of int end
let () = M557_0.(go [A557; B557 5; C557] (function A557 -> 0 | B557 n -> n + 1 | C557 -> 2) [A557, A557; A557, B557 2; A557, C557; B557 1, A557; B557 1, B557 2; B557 1, C557; C557, A557; C557, B557 2; C557, C557])
let () = M557_1.(go [A557 5; B557 5] (function A557 n -> n + 0 | B557 n -> n + 1) [A557 1, A557 2; A557 1, B557 2; B557 1, A557 2; B557 1, B557 2])
let () = print_newline ()

module M558_0 = struct type t = A558 | B558 of int | C558 end
module M558_1 = struct type t = A558 | C558 end
let () = M558_0.(go [A558; B558 5; C558] (function A558 -> 0 | B558 n -> n + 1 | C558 -> 2) [A558, A558; A558, B558 2; A558, C558; B558 1, A558; B558 1, B558 2; B558 1, C558; C558, A558; C558, B558 2; C558, C558])
let () = M558_1.(go [A558; C558] (function A558 -> 0 | C558 -> 1) [A558, A558; A558, C558; C558, A558; C558, C558])
let () = print_newline ()

module M559_0 = struct type t = A559 | B559 of int | C559 end
module M559_1 = struct type t = A559 | C559 of int end
let () = M559_0.(go [A559; B559 5; C559] (function A559 -> 0 | B559 n -> n + 1 | C559 -> 2) [A559, A559; A559, B559 2; A559, C559; B559 1, A559; B559 1, B559 2; B559 1, C559; C559, A559; C559, B559 2; C559, C559])
let () = M559_1.(go [A559; C559 5] (function A559 -> 0 | C559 n -> n + 1) [A559, A559; A559, C559 2; C559 1, A559; C559 1, C559 2])
let () = print_newline ()

module M560_0 = struct type t = A560 | B560 of int | C560 end
module M560_1 = struct type t = A560 of int | C560 end
let () = M560_0.(go [A560; B560 5; C560] (function A560 -> 0 | B560 n -> n + 1 | C560 -> 2) [A560, A560; A560, B560 2; A560, C560; B560 1, A560; B560 1, B560 2; B560 1, C560; C560, A560; C560, B560 2; C560, C560])
let () = M560_1.(go [A560 5; C560] (function A560 n -> n + 0 | C560 -> 1) [A560 1, A560 2; A560 1, C560; C560, A560 2; C560, C560])
let () = print_newline ()

module M561_0 = struct type t = A561 | B561 of int | C561 end
module M561_1 = struct type t = A561 of int | C561 of int end
let () = M561_0.(go [A561; B561 5; C561] (function A561 -> 0 | B561 n -> n + 1 | C561 -> 2) [A561, A561; A561, B561 2; A561, C561; B561 1, A561; B561 1, B561 2; B561 1, C561; C561, A561; C561, B561 2; C561, C561])
let () = M561_1.(go [A561 5; C561 5] (function A561 n -> n + 0 | C561 n -> n + 1) [A561 1, A561 2; A561 1, C561 2; C561 1, A561 2; C561 1, C561 2])
let () = print_newline ()

module M562_0 = struct type t = A562 | B562 of int | C562 end
module M562_1 = struct type t = B562 | A562 end
let () = M562_0.(go [A562; B562 5; C562] (function A562 -> 0 | B562 n -> n + 1 | C562 -> 2) [A562, A562; A562, B562 2; A562, C562; B562 1, A562; B562 1, B562 2; B562 1, C562; C562, A562; C562, B562 2; C562, C562])
let () = M562_1.(go [B562; A562] (function B562 -> 0 | A562 -> 1) [B562, B562; B562, A562; A562, B562; A562, A562])
let () = print_newline ()

module M563_0 = struct type t = A563 | B563 of int | C563 end
module M563_1 = struct type t = B563 | A563 of int end
let () = M563_0.(go [A563; B563 5; C563] (function A563 -> 0 | B563 n -> n + 1 | C563 -> 2) [A563, A563; A563, B563 2; A563, C563; B563 1, A563; B563 1, B563 2; B563 1, C563; C563, A563; C563, B563 2; C563, C563])
let () = M563_1.(go [B563; A563 5] (function B563 -> 0 | A563 n -> n + 1) [B563, B563; B563, A563 2; A563 1, B563; A563 1, A563 2])
let () = print_newline ()

module M564_0 = struct type t = A564 | B564 of int | C564 end
module M564_1 = struct type t = B564 of int | A564 end
let () = M564_0.(go [A564; B564 5; C564] (function A564 -> 0 | B564 n -> n + 1 | C564 -> 2) [A564, A564; A564, B564 2; A564, C564; B564 1, A564; B564 1, B564 2; B564 1, C564; C564, A564; C564, B564 2; C564, C564])
let () = M564_1.(go [B564 5; A564] (function B564 n -> n + 0 | A564 -> 1) [B564 1, B564 2; B564 1, A564; A564, B564 2; A564, A564])
let () = print_newline ()

module M565_0 = struct type t = A565 | B565 of int | C565 end
module M565_1 = struct type t = B565 of int | A565 of int end
let () = M565_0.(go [A565; B565 5; C565] (function A565 -> 0 | B565 n -> n + 1 | C565 -> 2) [A565, A565; A565, B565 2; A565, C565; B565 1, A565; B565 1, B565 2; B565 1, C565; C565, A565; C565, B565 2; C565, C565])
let () = M565_1.(go [B565 5; A565 5] (function B565 n -> n + 0 | A565 n -> n + 1) [B565 1, B565 2; B565 1, A565 2; A565 1, B565 2; A565 1, A565 2])
let () = print_newline ()

module M566_0 = struct type t = A566 | B566 of int | C566 end
module M566_1 = struct type t = B566 | C566 end
let () = M566_0.(go [A566; B566 5; C566] (function A566 -> 0 | B566 n -> n + 1 | C566 -> 2) [A566, A566; A566, B566 2; A566, C566; B566 1, A566; B566 1, B566 2; B566 1, C566; C566, A566; C566, B566 2; C566, C566])
let () = M566_1.(go [B566; C566] (function B566 -> 0 | C566 -> 1) [B566, B566; B566, C566; C566, B566; C566, C566])
let () = print_newline ()

module M567_0 = struct type t = A567 | B567 of int | C567 end
module M567_1 = struct type t = B567 | C567 of int end
let () = M567_0.(go [A567; B567 5; C567] (function A567 -> 0 | B567 n -> n + 1 | C567 -> 2) [A567, A567; A567, B567 2; A567, C567; B567 1, A567; B567 1, B567 2; B567 1, C567; C567, A567; C567, B567 2; C567, C567])
let () = M567_1.(go [B567; C567 5] (function B567 -> 0 | C567 n -> n + 1) [B567, B567; B567, C567 2; C567 1, B567; C567 1, C567 2])
let () = print_newline ()

module M568_0 = struct type t = A568 | B568 of int | C568 end
module M568_1 = struct type t = B568 of int | C568 end
let () = M568_0.(go [A568; B568 5; C568] (function A568 -> 0 | B568 n -> n + 1 | C568 -> 2) [A568, A568; A568, B568 2; A568, C568; B568 1, A568; B568 1, B568 2; B568 1, C568; C568, A568; C568, B568 2; C568, C568])
let () = M568_1.(go [B568 5; C568] (function B568 n -> n + 0 | C568 -> 1) [B568 1, B568 2; B568 1, C568; C568, B568 2; C568, C568])
let () = print_newline ()

module M569_0 = struct type t = A569 | B569 of int | C569 end
module M569_1 = struct type t = B569 of int | C569 of int end
let () = M569_0.(go [A569; B569 5; C569] (function A569 -> 0 | B569 n -> n + 1 | C569 -> 2) [A569, A569; A569, B569 2; A569, C569; B569 1, A569; B569 1, B569 2; B569 1, C569; C569, A569; C569, B569 2; C569, C569])
let () = M569_1.(go [B569 5; C569 5] (function B569 n -> n + 0 | C569 n -> n + 1) [B569 1, B569 2; B569 1, C569 2; C569 1, B569 2; C569 1, C569 2])
let () = print_newline ()

module M570_0 = struct type t = A570 | B570 of int | C570 end
module M570_1 = struct type t = C570 | A570 end
let () = M570_0.(go [A570; B570 5; C570] (function A570 -> 0 | B570 n -> n + 1 | C570 -> 2) [A570, A570; A570, B570 2; B570 1, A570; B570 1, B570 2; B570 1, C570; C570, B570 2; C570, C570])
let () = M570_1.(go [C570; A570] (function C570 -> 0 | A570 -> 1) [C570, C570; A570, A570])
let () = print_newline ()

module M571_0 = struct type t = A571 | B571 of int | C571 end
module M571_1 = struct type t = C571 | A571 of int end
let () = M571_0.(go [A571; B571 5; C571] (function A571 -> 0 | B571 n -> n + 1 | C571 -> 2) [A571, A571; A571, B571 2; A571, C571; B571 1, A571; B571 1, B571 2; B571 1, C571; C571, A571; C571, B571 2; C571, C571])
let () = M571_1.(go [C571; A571 5] (function C571 -> 0 | A571 n -> n + 1) [C571, C571; C571, A571 2; A571 1, C571; A571 1, A571 2])
let () = print_newline ()

module M572_0 = struct type t = A572 | B572 of int | C572 end
module M572_1 = struct type t = C572 of int | A572 end
let () = M572_0.(go [A572; B572 5; C572] (function A572 -> 0 | B572 n -> n + 1 | C572 -> 2) [A572, A572; A572, B572 2; A572, C572; B572 1, A572; B572 1, B572 2; B572 1, C572; C572, A572; C572, B572 2; C572, C572])
let () = M572_1.(go [C572 5; A572] (function C572 n -> n + 0 | A572 -> 1) [C572 1, C572 2; C572 1, A572; A572, C572 2; A572, A572])
let () = print_newline ()

module M573_0 = struct type t = A573 | B573 of int | C573 end
module M573_1 = struct type t = C573 of int | A573 of int end
let () = M573_0.(go [A573; B573 5; C573] (function A573 -> 0 | B573 n -> n + 1 | C573 -> 2) [A573, A573; A573, B573 2; A573, C573; B573 1, A573; B573 1, B573 2; B573 1, C573; C573, A573; C573, B573 2; C573, C573])
let () = M573_1.(go [C573 5; A573 5] (function C573 n -> n + 0 | A573 n -> n + 1) [C573 1, C573 2; C573 1, A573 2; A573 1, C573 2; A573 1, A573 2])
let () = print_newline ()

module M574_0 = struct type t = A574 | B574 of int | C574 end
module M574_1 = struct type t = C574 | B574 end
let () = M574_0.(go [A574; B574 5; C574] (function A574 -> 0 | B574 n -> n + 1 | C574 -> 2) [A574, A574; A574, B574 2; A574, C574; B574 1, A574; B574 1, B574 2; B574 1, C574; C574, A574; C574, B574 2; C574, C574])
let () = M574_1.(go [C574; B574] (function C574 -> 0 | B574 -> 1) [C574, C574; C574, B574; B574, C574; B574, B574])
let () = print_newline ()

module M575_0 = struct type t = A575 | B575 of int | C575 end
module M575_1 = struct type t = C575 | B575 of int end
let () = M575_0.(go [A575; B575 5; C575] (function A575 -> 0 | B575 n -> n + 1 | C575 -> 2) [A575, A575; A575, B575 2; A575, C575; B575 1, A575; B575 1, B575 2; B575 1, C575; C575, A575; C575, B575 2; C575, C575])
let () = M575_1.(go [C575; B575 5] (function C575 -> 0 | B575 n -> n + 1) [C575, C575; C575, B575 2; B575 1, C575; B575 1, B575 2])
let () = print_newline ()

module M576_0 = struct type t = A576 | B576 of int | C576 end
module M576_1 = struct type t = C576 of int | B576 end
let () = M576_0.(go [A576; B576 5; C576] (function A576 -> 0 | B576 n -> n + 1 | C576 -> 2) [A576, A576; A576, B576 2; A576, C576; B576 1, A576; B576 1, B576 2; B576 1, C576; C576, A576; C576, B576 2; C576, C576])
let () = M576_1.(go [C576 5; B576] (function C576 n -> n + 0 | B576 -> 1) [C576 1, C576 2; C576 1, B576; B576, C576 2; B576, B576])
let () = print_newline ()

module M577_0 = struct type t = A577 | B577 of int | C577 end
module M577_1 = struct type t = C577 of int | B577 of int end
let () = M577_0.(go [A577; B577 5; C577] (function A577 -> 0 | B577 n -> n + 1 | C577 -> 2) [A577, A577; A577, B577 2; A577, C577; B577 1, A577; B577 1, B577 2; B577 1, C577; C577, A577; C577, B577 2; C577, C577])
let () = M577_1.(go [C577 5; B577 5] (function C577 n -> n + 0 | B577 n -> n + 1) [C577 1, C577 2; C577 1, B577 2; B577 1, C577 2; B577 1, B577 2])
let () = print_newline ()

module M578_0 = struct type t = A578 | B578 of int | C578 end
module M578_1 = struct type t = A578 | B578 | C578 end
let () = M578_0.(go [A578; B578 5; C578] (function A578 -> 0 | B578 n -> n + 1 | C578 -> 2) [A578, A578; A578, B578 2; A578, C578; B578 1, A578; B578 1, B578 2; B578 1, C578; C578, A578; C578, B578 2; C578, C578])
let () = M578_1.(go [A578; B578; C578] (function A578 -> 0 | B578 -> 1 | C578 -> 2) [A578, A578; A578, B578; A578, C578; B578, A578; B578, B578; B578, C578; C578, A578; C578, B578; C578, C578])
let () = print_newline ()

module M579_0 = struct type t = A579 | B579 of int | C579 end
module M579_1 = struct type t = A579 | B579 | C579 of int end
let () = M579_0.(go [A579; B579 5; C579] (function A579 -> 0 | B579 n -> n + 1 | C579 -> 2) [A579, A579; A579, B579 2; A579, C579; B579 1, A579; B579 1, B579 2; B579 1, C579; C579, A579; C579, B579 2; C579, C579])
let () = M579_1.(go [A579; B579; C579 5] (function A579 -> 0 | B579 -> 1 | C579 n -> n + 2) [A579, A579; A579, B579; A579, C579 2; B579, A579; B579, B579; B579, C579 2; C579 1, A579; C579 1, B579; C579 1, C579 2])
let () = print_newline ()

module M580_0 = struct type t = A580 | B580 of int | C580 end
module M580_1 = struct type t = A580 | B580 of int | C580 end
let () = M580_0.(go [A580; B580 5; C580] (function A580 -> 0 | B580 n -> n + 1 | C580 -> 2) [A580, A580; A580, B580 2; A580, C580; B580 1, A580; B580 1, B580 2; B580 1, C580; C580, A580; C580, B580 2; C580, C580])
let () = M580_1.(go [A580; B580 5; C580] (function A580 -> 0 | B580 n -> n + 1 | C580 -> 2) [A580, A580; A580, B580 2; A580, C580; B580 1, A580; B580 1, B580 2; B580 1, C580; C580, A580; C580, B580 2; C580, C580])
let () = print_newline ()

module M581_0 = struct type t = A581 | B581 of int | C581 end
module M581_1 = struct type t = A581 | B581 of int | C581 of int end
let () = M581_0.(go [A581; B581 5; C581] (function A581 -> 0 | B581 n -> n + 1 | C581 -> 2) [A581, A581; A581, B581 2; A581, C581; B581 1, A581; B581 1, B581 2; B581 1, C581; C581, A581; C581, B581 2; C581, C581])
let () = M581_1.(go [A581; B581 5; C581 5] (function A581 -> 0 | B581 n -> n + 1 | C581 n -> n + 2) [A581, A581; A581, B581 2; A581, C581 2; B581 1, A581; B581 1, B581 2; B581 1, C581 2; C581 1, A581; C581 1, B581 2; C581 1, C581 2])
let () = print_newline ()

module M582_0 = struct type t = A582 | B582 of int | C582 end
module M582_1 = struct type t = A582 of int | B582 | C582 end
let () = M582_0.(go [A582; B582 5; C582] (function A582 -> 0 | B582 n -> n + 1 | C582 -> 2) [A582, A582; A582, B582 2; A582, C582; B582 1, A582; B582 1, B582 2; B582 1, C582; C582, A582; C582, B582 2; C582, C582])
let () = M582_1.(go [A582 5; B582; C582] (function A582 n -> n + 0 | B582 -> 1 | C582 -> 2) [A582 1, A582 2; A582 1, B582; A582 1, C582; B582, A582 2; B582, B582; B582, C582; C582, A582 2; C582, B582; C582, C582])
let () = print_newline ()

module M583_0 = struct type t = A583 | B583 of int | C583 end
module M583_1 = struct type t = A583 of int | B583 | C583 of int end
let () = M583_0.(go [A583; B583 5; C583] (function A583 -> 0 | B583 n -> n + 1 | C583 -> 2) [A583, A583; A583, B583 2; A583, C583; B583 1, A583; B583 1, B583 2; B583 1, C583; C583, A583; C583, B583 2; C583, C583])
let () = M583_1.(go [A583 5; B583; C583 5] (function A583 n -> n + 0 | B583 -> 1 | C583 n -> n + 2) [A583 1, A583 2; A583 1, B583; A583 1, C583 2; B583, A583 2; B583, B583; B583, C583 2; C583 1, A583 2; C583 1, B583; C583 1, C583 2])
let () = print_newline ()

module M584_0 = struct type t = A584 | B584 of int | C584 end
module M584_1 = struct type t = A584 of int | B584 of int | C584 end
let () = M584_0.(go [A584; B584 5; C584] (function A584 -> 0 | B584 n -> n + 1 | C584 -> 2) [A584, A584; A584, B584 2; A584, C584; B584 1, A584; B584 1, B584 2; B584 1, C584; C584, A584; C584, B584 2; C584, C584])
let () = M584_1.(go [A584 5; B584 5; C584] (function A584 n -> n + 0 | B584 n -> n + 1 | C584 -> 2) [A584 1, A584 2; A584 1, B584 2; A584 1, C584; B584 1, A584 2; B584 1, B584 2; B584 1, C584; C584, A584 2; C584, B584 2; C584, C584])
let () = print_newline ()

module M585_0 = struct type t = A585 | B585 of int | C585 end
module M585_1 = struct type t = A585 of int | B585 of int | C585 of int end
let () = M585_0.(go [A585; B585 5; C585] (function A585 -> 0 | B585 n -> n + 1 | C585 -> 2) [A585, A585; A585, B585 2; A585, C585; B585 1, A585; B585 1, B585 2; B585 1, C585; C585, A585; C585, B585 2; C585, C585])
let () = M585_1.(go [A585 5; B585 5; C585 5] (function A585 n -> n + 0 | B585 n -> n + 1 | C585 n -> n + 2) [A585 1, A585 2; A585 1, B585 2; A585 1, C585 2; B585 1, A585 2; B585 1, B585 2; B585 1, C585 2; C585 1, A585 2; C585 1, B585 2; C585 1, C585 2])
let () = print_newline ()

module M586_0 = struct type t = A586 | B586 of int | C586 end
module M586_1 = struct type t = A586 | C586 | B586 end
let () = M586_0.(go [A586; B586 5; C586] (function A586 -> 0 | B586 n -> n + 1 | C586 -> 2) [A586, A586; A586, B586 2; A586, C586; B586 1, A586; B586 1, B586 2; B586 1, C586; C586, A586; C586, B586 2; C586, C586])
let () = M586_1.(go [A586; C586; B586] (function A586 -> 0 | C586 -> 1 | B586 -> 2) [A586, A586; A586, C586; A586, B586; C586, A586; C586, C586; C586, B586; B586, A586; B586, C586; B586, B586])
let () = print_newline ()

module M587_0 = struct type t = A587 | B587 of int | C587 end
module M587_1 = struct type t = A587 | C587 | B587 of int end
let () = M587_0.(go [A587; B587 5; C587] (function A587 -> 0 | B587 n -> n + 1 | C587 -> 2) [A587, A587; A587, B587 2; A587, C587; B587 1, A587; B587 1, B587 2; B587 1, C587; C587, A587; C587, B587 2; C587, C587])
let () = M587_1.(go [A587; C587; B587 5] (function A587 -> 0 | C587 -> 1 | B587 n -> n + 2) [A587, A587; A587, C587; A587, B587 2; C587, A587; C587, C587; C587, B587 2; B587 1, A587; B587 1, C587; B587 1, B587 2])
let () = print_newline ()

module M588_0 = struct type t = A588 | B588 of int | C588 end
module M588_1 = struct type t = A588 | C588 of int | B588 end
let () = M588_0.(go [A588; B588 5; C588] (function A588 -> 0 | B588 n -> n + 1 | C588 -> 2) [A588, A588; A588, B588 2; A588, C588; B588 1, A588; B588 1, B588 2; B588 1, C588; C588, A588; C588, B588 2; C588, C588])
let () = M588_1.(go [A588; C588 5; B588] (function A588 -> 0 | C588 n -> n + 1 | B588 -> 2) [A588, A588; A588, C588 2; A588, B588; C588 1, A588; C588 1, C588 2; C588 1, B588; B588, A588; B588, C588 2; B588, B588])
let () = print_newline ()

module M589_0 = struct type t = A589 | B589 of int | C589 end
module M589_1 = struct type t = A589 | C589 of int | B589 of int end
let () = M589_0.(go [A589; B589 5; C589] (function A589 -> 0 | B589 n -> n + 1 | C589 -> 2) [A589, A589; A589, B589 2; A589, C589; B589 1, A589; B589 1, B589 2; B589 1, C589; C589, A589; C589, B589 2; C589, C589])
let () = M589_1.(go [A589; C589 5; B589 5] (function A589 -> 0 | C589 n -> n + 1 | B589 n -> n + 2) [A589, A589; A589, C589 2; A589, B589 2; C589 1, A589; C589 1, C589 2; C589 1, B589 2; B589 1, A589; B589 1, C589 2; B589 1, B589 2])
let () = print_newline ()

module M590_0 = struct type t = A590 | B590 of int | C590 end
module M590_1 = struct type t = A590 of int | C590 | B590 end
let () = M590_0.(go [A590; B590 5; C590] (function A590 -> 0 | B590 n -> n + 1 | C590 -> 2) [A590, A590; A590, B590 2; A590, C590; B590 1, A590; B590 1, B590 2; B590 1, C590; C590, A590; C590, B590 2; C590, C590])
let () = M590_1.(go [A590 5; C590; B590] (function A590 n -> n + 0 | C590 -> 1 | B590 -> 2) [A590 1, A590 2; A590 1, C590; A590 1, B590; C590, A590 2; C590, C590; C590, B590; B590, A590 2; B590, C590; B590, B590])
let () = print_newline ()

module M591_0 = struct type t = A591 | B591 of int | C591 end
module M591_1 = struct type t = A591 of int | C591 | B591 of int end
let () = M591_0.(go [A591; B591 5; C591] (function A591 -> 0 | B591 n -> n + 1 | C591 -> 2) [A591, A591; A591, B591 2; A591, C591; B591 1, A591; B591 1, B591 2; B591 1, C591; C591, A591; C591, B591 2; C591, C591])
let () = M591_1.(go [A591 5; C591; B591 5] (function A591 n -> n + 0 | C591 -> 1 | B591 n -> n + 2) [A591 1, A591 2; A591 1, C591; A591 1, B591 2; C591, A591 2; C591, C591; C591, B591 2; B591 1, A591 2; B591 1, C591; B591 1, B591 2])
let () = print_newline ()

module M592_0 = struct type t = A592 | B592 of int | C592 end
module M592_1 = struct type t = A592 of int | C592 of int | B592 end
let () = M592_0.(go [A592; B592 5; C592] (function A592 -> 0 | B592 n -> n + 1 | C592 -> 2) [A592, A592; A592, B592 2; A592, C592; B592 1, A592; B592 1, B592 2; B592 1, C592; C592, A592; C592, B592 2; C592, C592])
let () = M592_1.(go [A592 5; C592 5; B592] (function A592 n -> n + 0 | C592 n -> n + 1 | B592 -> 2) [A592 1, A592 2; A592 1, C592 2; A592 1, B592; C592 1, A592 2; C592 1, C592 2; C592 1, B592; B592, A592 2; B592, C592 2; B592, B592])
let () = print_newline ()

module M593_0 = struct type t = A593 | B593 of int | C593 end
module M593_1 = struct type t = A593 of int | C593 of int | B593 of int end
let () = M593_0.(go [A593; B593 5; C593] (function A593 -> 0 | B593 n -> n + 1 | C593 -> 2) [A593, A593; A593, B593 2; A593, C593; B593 1, A593; B593 1, B593 2; B593 1, C593; C593, A593; C593, B593 2; C593, C593])
let () = M593_1.(go [A593 5; C593 5; B593 5] (function A593 n -> n + 0 | C593 n -> n + 1 | B593 n -> n + 2) [A593 1, A593 2; A593 1, C593 2; A593 1, B593 2; C593 1, A593 2; C593 1, C593 2; C593 1, B593 2; B593 1, A593 2; B593 1, C593 2; B593 1, B593 2])
let () = print_newline ()

module M594_0 = struct type t = A594 | B594 of int | C594 end
module M594_1 = struct type t = B594 | A594 | C594 end
let () = M594_0.(go [A594; B594 5; C594] (function A594 -> 0 | B594 n -> n + 1 | C594 -> 2) [A594, A594; A594, B594 2; A594, C594; B594 1, A594; B594 1, B594 2; B594 1, C594; C594, A594; C594, B594 2; C594, C594])
let () = M594_1.(go [B594; A594; C594] (function B594 -> 0 | A594 -> 1 | C594 -> 2) [B594, B594; B594, A594; B594, C594; A594, B594; A594, A594; A594, C594; C594, B594; C594, A594; C594, C594])
let () = print_newline ()

module M595_0 = struct type t = A595 | B595 of int | C595 end
module M595_1 = struct type t = B595 | A595 | C595 of int end
let () = M595_0.(go [A595; B595 5; C595] (function A595 -> 0 | B595 n -> n + 1 | C595 -> 2) [A595, A595; A595, B595 2; A595, C595; B595 1, A595; B595 1, B595 2; B595 1, C595; C595, A595; C595, B595 2; C595, C595])
let () = M595_1.(go [B595; A595; C595 5] (function B595 -> 0 | A595 -> 1 | C595 n -> n + 2) [B595, B595; B595, A595; B595, C595 2; A595, B595; A595, A595; A595, C595 2; C595 1, B595; C595 1, A595; C595 1, C595 2])
let () = print_newline ()

module M596_0 = struct type t = A596 | B596 of int | C596 end
module M596_1 = struct type t = B596 | A596 of int | C596 end
let () = M596_0.(go [A596; B596 5; C596] (function A596 -> 0 | B596 n -> n + 1 | C596 -> 2) [A596, A596; A596, B596 2; A596, C596; B596 1, A596; B596 1, B596 2; B596 1, C596; C596, A596; C596, B596 2; C596, C596])
let () = M596_1.(go [B596; A596 5; C596] (function B596 -> 0 | A596 n -> n + 1 | C596 -> 2) [B596, B596; B596, A596 2; B596, C596; A596 1, B596; A596 1, A596 2; A596 1, C596; C596, B596; C596, A596 2; C596, C596])
let () = print_newline ()

module M597_0 = struct type t = A597 | B597 of int | C597 end
module M597_1 = struct type t = B597 | A597 of int | C597 of int end
let () = M597_0.(go [A597; B597 5; C597] (function A597 -> 0 | B597 n -> n + 1 | C597 -> 2) [A597, A597; A597, B597 2; A597, C597; B597 1, A597; B597 1, B597 2; B597 1, C597; C597, A597; C597, B597 2; C597, C597])
let () = M597_1.(go [B597; A597 5; C597 5] (function B597 -> 0 | A597 n -> n + 1 | C597 n -> n + 2) [B597, B597; B597, A597 2; B597, C597 2; A597 1, B597; A597 1, A597 2; A597 1, C597 2; C597 1, B597; C597 1, A597 2; C597 1, C597 2])
let () = print_newline ()

module M598_0 = struct type t = A598 | B598 of int | C598 end
module M598_1 = struct type t = B598 of int | A598 | C598 end
let () = M598_0.(go [A598; B598 5; C598] (function A598 -> 0 | B598 n -> n + 1 | C598 -> 2) [A598, A598; A598, B598 2; A598, C598; B598 1, A598; B598 1, B598 2; B598 1, C598; C598, A598; C598, B598 2; C598, C598])
let () = M598_1.(go [B598 5; A598; C598] (function B598 n -> n + 0 | A598 -> 1 | C598 -> 2) [B598 1, B598 2; B598 1, A598; B598 1, C598; A598, B598 2; A598, A598; A598, C598; C598, B598 2; C598, A598; C598, C598])
let () = print_newline ()

module M599_0 = struct type t = A599 | B599 of int | C599 end
module M599_1 = struct type t = B599 of int | A599 | C599 of int end
let () = M599_0.(go [A599; B599 5; C599] (function A599 -> 0 | B599 n -> n + 1 | C599 -> 2) [A599, A599; A599, B599 2; A599, C599; B599 1, A599; B599 1, B599 2; B599 1, C599; C599, A599; C599, B599 2; C599, C599])
let () = M599_1.(go [B599 5; A599; C599 5] (function B599 n -> n + 0 | A599 -> 1 | C599 n -> n + 2) [B599 1, B599 2; B599 1, A599; B599 1, C599 2; A599, B599 2; A599, A599; A599, C599 2; C599 1, B599 2; C599 1, A599; C599 1, C599 2])
let () = print_newline ()

module M600_0 = struct type t = A600 | B600 of int | C600 end
module M600_1 = struct type t = B600 of int | A600 of int | C600 end
let () = M600_0.(go [A600; B600 5; C600] (function A600 -> 0 | B600 n -> n + 1 | C600 -> 2) [A600, A600; A600, B600 2; A600, C600; B600 1, A600; B600 1, B600 2; B600 1, C600; C600, A600; C600, B600 2; C600, C600])
let () = M600_1.(go [B600 5; A600 5; C600] (function B600 n -> n + 0 | A600 n -> n + 1 | C600 -> 2) [B600 1, B600 2; B600 1, A600 2; B600 1, C600; A600 1, B600 2; A600 1, A600 2; A600 1, C600; C600, B600 2; C600, A600 2; C600, C600])
let () = print_newline ()

module M601_0 = struct type t = A601 | B601 of int | C601 end
module M601_1 = struct type t = B601 of int | A601 of int | C601 of int end
let () = M601_0.(go [A601; B601 5; C601] (function A601 -> 0 | B601 n -> n + 1 | C601 -> 2) [A601, A601; A601, B601 2; A601, C601; B601 1, A601; B601 1, B601 2; B601 1, C601; C601, A601; C601, B601 2; C601, C601])
let () = M601_1.(go [B601 5; A601 5; C601 5] (function B601 n -> n + 0 | A601 n -> n + 1 | C601 n -> n + 2) [B601 1, B601 2; B601 1, A601 2; B601 1, C601 2; A601 1, B601 2; A601 1, A601 2; A601 1, C601 2; C601 1, B601 2; C601 1, A601 2; C601 1, C601 2])
let () = print_newline ()

module M602_0 = struct type t = A602 | B602 of int | C602 end
module M602_1 = struct type t = B602 | C602 | A602 end
let () = M602_0.(go [A602; B602 5; C602] (function A602 -> 0 | B602 n -> n + 1 | C602 -> 2) [A602, A602; A602, B602 2; B602 1, A602; B602 1, B602 2; B602 1, C602; C602, B602 2; C602, C602])
let () = M602_1.(go [B602; C602; A602] (function B602 -> 0 | C602 -> 1 | A602 -> 2) [B602, B602; B602, C602; B602, A602; C602, B602; C602, C602; A602, B602; A602, A602])
let () = print_newline ()

module M603_0 = struct type t = A603 | B603 of int | C603 end
module M603_1 = struct type t = B603 | C603 | A603 of int end
let () = M603_0.(go [A603; B603 5; C603] (function A603 -> 0 | B603 n -> n + 1 | C603 -> 2) [A603, A603; A603, B603 2; A603, C603; B603 1, A603; B603 1, B603 2; B603 1, C603; C603, A603; C603, B603 2; C603, C603])
let () = M603_1.(go [B603; C603; A603 5] (function B603 -> 0 | C603 -> 1 | A603 n -> n + 2) [B603, B603; B603, C603; B603, A603 2; C603, B603; C603, C603; C603, A603 2; A603 1, B603; A603 1, C603; A603 1, A603 2])
let () = print_newline ()

module M604_0 = struct type t = A604 | B604 of int | C604 end
module M604_1 = struct type t = B604 | C604 of int | A604 end
let () = M604_0.(go [A604; B604 5; C604] (function A604 -> 0 | B604 n -> n + 1 | C604 -> 2) [A604, A604; A604, B604 2; A604, C604; B604 1, A604; B604 1, B604 2; B604 1, C604; C604, A604; C604, B604 2; C604, C604])
let () = M604_1.(go [B604; C604 5; A604] (function B604 -> 0 | C604 n -> n + 1 | A604 -> 2) [B604, B604; B604, C604 2; B604, A604; C604 1, B604; C604 1, C604 2; C604 1, A604; A604, B604; A604, C604 2; A604, A604])
let () = print_newline ()

module M605_0 = struct type t = A605 | B605 of int | C605 end
module M605_1 = struct type t = B605 | C605 of int | A605 of int end
let () = M605_0.(go [A605; B605 5; C605] (function A605 -> 0 | B605 n -> n + 1 | C605 -> 2) [A605, A605; A605, B605 2; A605, C605; B605 1, A605; B605 1, B605 2; B605 1, C605; C605, A605; C605, B605 2; C605, C605])
let () = M605_1.(go [B605; C605 5; A605 5] (function B605 -> 0 | C605 n -> n + 1 | A605 n -> n + 2) [B605, B605; B605, C605 2; B605, A605 2; C605 1, B605; C605 1, C605 2; C605 1, A605 2; A605 1, B605; A605 1, C605 2; A605 1, A605 2])
let () = print_newline ()

module M606_0 = struct type t = A606 | B606 of int | C606 end
module M606_1 = struct type t = B606 of int | C606 | A606 end
let () = M606_0.(go [A606; B606 5; C606] (function A606 -> 0 | B606 n -> n + 1 | C606 -> 2) [A606, A606; A606, B606 2; B606 1, A606; B606 1, B606 2; B606 1, C606; C606, B606 2; C606, C606])
let () = M606_1.(go [B606 5; C606; A606] (function B606 n -> n + 0 | C606 -> 1 | A606 -> 2) [B606 1, B606 2; B606 1, C606; B606 1, A606; C606, B606 2; C606, C606; A606, B606 2; A606, A606])
let () = print_newline ()

module M607_0 = struct type t = A607 | B607 of int | C607 end
module M607_1 = struct type t = B607 of int | C607 | A607 of int end
let () = M607_0.(go [A607; B607 5; C607] (function A607 -> 0 | B607 n -> n + 1 | C607 -> 2) [A607, A607; A607, B607 2; A607, C607; B607 1, A607; B607 1, B607 2; B607 1, C607; C607, A607; C607, B607 2; C607, C607])
let () = M607_1.(go [B607 5; C607; A607 5] (function B607 n -> n + 0 | C607 -> 1 | A607 n -> n + 2) [B607 1, B607 2; B607 1, C607; B607 1, A607 2; C607, B607 2; C607, C607; C607, A607 2; A607 1, B607 2; A607 1, C607; A607 1, A607 2])
let () = print_newline ()

module M608_0 = struct type t = A608 | B608 of int | C608 end
module M608_1 = struct type t = B608 of int | C608 of int | A608 end
let () = M608_0.(go [A608; B608 5; C608] (function A608 -> 0 | B608 n -> n + 1 | C608 -> 2) [A608, A608; A608, B608 2; A608, C608; B608 1, A608; B608 1, B608 2; B608 1, C608; C608, A608; C608, B608 2; C608, C608])
let () = M608_1.(go [B608 5; C608 5; A608] (function B608 n -> n + 0 | C608 n -> n + 1 | A608 -> 2) [B608 1, B608 2; B608 1, C608 2; B608 1, A608; C608 1, B608 2; C608 1, C608 2; C608 1, A608; A608, B608 2; A608, C608 2; A608, A608])
let () = print_newline ()

module M609_0 = struct type t = A609 | B609 of int | C609 end
module M609_1 = struct type t = B609 of int | C609 of int | A609 of int end
let () = M609_0.(go [A609; B609 5; C609] (function A609 -> 0 | B609 n -> n + 1 | C609 -> 2) [A609, A609; A609, B609 2; A609, C609; B609 1, A609; B609 1, B609 2; B609 1, C609; C609, A609; C609, B609 2; C609, C609])
let () = M609_1.(go [B609 5; C609 5; A609 5] (function B609 n -> n + 0 | C609 n -> n + 1 | A609 n -> n + 2) [B609 1, B609 2; B609 1, C609 2; B609 1, A609 2; C609 1, B609 2; C609 1, C609 2; C609 1, A609 2; A609 1, B609 2; A609 1, C609 2; A609 1, A609 2])
let () = print_newline ()

module M610_0 = struct type t = A610 | B610 of int | C610 end
module M610_1 = struct type t = C610 | A610 | B610 end
let () = M610_0.(go [A610; B610 5; C610] (function A610 -> 0 | B610 n -> n + 1 | C610 -> 2) [A610, A610; A610, B610 2; B610 1, A610; B610 1, B610 2; B610 1, C610; C610, B610 2; C610, C610])
let () = M610_1.(go [C610; A610; B610] (function C610 -> 0 | A610 -> 1 | B610 -> 2) [C610, C610; C610, B610; A610, A610; A610, B610; B610, C610; B610, A610; B610, B610])
let () = print_newline ()

module M611_0 = struct type t = A611 | B611 of int | C611 end
module M611_1 = struct type t = C611 | A611 | B611 of int end
let () = M611_0.(go [A611; B611 5; C611] (function A611 -> 0 | B611 n -> n + 1 | C611 -> 2) [A611, A611; A611, B611 2; B611 1, A611; B611 1, B611 2; B611 1, C611; C611, B611 2; C611, C611])
let () = M611_1.(go [C611; A611; B611 5] (function C611 -> 0 | A611 -> 1 | B611 n -> n + 2) [C611, C611; C611, B611 2; A611, A611; A611, B611 2; B611 1, C611; B611 1, A611; B611 1, B611 2])
let () = print_newline ()

module M612_0 = struct type t = A612 | B612 of int | C612 end
module M612_1 = struct type t = C612 | A612 of int | B612 end
let () = M612_0.(go [A612; B612 5; C612] (function A612 -> 0 | B612 n -> n + 1 | C612 -> 2) [A612, A612; A612, B612 2; A612, C612; B612 1, A612; B612 1, B612 2; B612 1, C612; C612, A612; C612, B612 2; C612, C612])
let () = M612_1.(go [C612; A612 5; B612] (function C612 -> 0 | A612 n -> n + 1 | B612 -> 2) [C612, C612; C612, A612 2; C612, B612; A612 1, C612; A612 1, A612 2; A612 1, B612; B612, C612; B612, A612 2; B612, B612])
let () = print_newline ()

module M613_0 = struct type t = A613 | B613 of int | C613 end
module M613_1 = struct type t = C613 | A613 of int | B613 of int end
let () = M613_0.(go [A613; B613 5; C613] (function A613 -> 0 | B613 n -> n + 1 | C613 -> 2) [A613, A613; A613, B613 2; A613, C613; B613 1, A613; B613 1, B613 2; B613 1, C613; C613, A613; C613, B613 2; C613, C613])
let () = M613_1.(go [C613; A613 5; B613 5] (function C613 -> 0 | A613 n -> n + 1 | B613 n -> n + 2) [C613, C613; C613, A613 2; C613, B613 2; A613 1, C613; A613 1, A613 2; A613 1, B613 2; B613 1, C613; B613 1, A613 2; B613 1, B613 2])
let () = print_newline ()

module M614_0 = struct type t = A614 | B614 of int | C614 end
module M614_1 = struct type t = C614 of int | A614 | B614 end
let () = M614_0.(go [A614; B614 5; C614] (function A614 -> 0 | B614 n -> n + 1 | C614 -> 2) [A614, A614; A614, B614 2; A614, C614; B614 1, A614; B614 1, B614 2; B614 1, C614; C614, A614; C614, B614 2; C614, C614])
let () = M614_1.(go [C614 5; A614; B614] (function C614 n -> n + 0 | A614 -> 1 | B614 -> 2) [C614 1, C614 2; C614 1, A614; C614 1, B614; A614, C614 2; A614, A614; A614, B614; B614, C614 2; B614, A614; B614, B614])
let () = print_newline ()

module M615_0 = struct type t = A615 | B615 of int | C615 end
module M615_1 = struct type t = C615 of int | A615 | B615 of int end
let () = M615_0.(go [A615; B615 5; C615] (function A615 -> 0 | B615 n -> n + 1 | C615 -> 2) [A615, A615; A615, B615 2; A615, C615; B615 1, A615; B615 1, B615 2; B615 1, C615; C615, A615; C615, B615 2; C615, C615])
let () = M615_1.(go [C615 5; A615; B615 5] (function C615 n -> n + 0 | A615 -> 1 | B615 n -> n + 2) [C615 1, C615 2; C615 1, A615; C615 1, B615 2; A615, C615 2; A615, A615; A615, B615 2; B615 1, C615 2; B615 1, A615; B615 1, B615 2])
let () = print_newline ()

module M616_0 = struct type t = A616 | B616 of int | C616 end
module M616_1 = struct type t = C616 of int | A616 of int | B616 end
let () = M616_0.(go [A616; B616 5; C616] (function A616 -> 0 | B616 n -> n + 1 | C616 -> 2) [A616, A616; A616, B616 2; A616, C616; B616 1, A616; B616 1, B616 2; B616 1, C616; C616, A616; C616, B616 2; C616, C616])
let () = M616_1.(go [C616 5; A616 5; B616] (function C616 n -> n + 0 | A616 n -> n + 1 | B616 -> 2) [C616 1, C616 2; C616 1, A616 2; C616 1, B616; A616 1, C616 2; A616 1, A616 2; A616 1, B616; B616, C616 2; B616, A616 2; B616, B616])
let () = print_newline ()

module M617_0 = struct type t = A617 | B617 of int | C617 end
module M617_1 = struct type t = C617 of int | A617 of int | B617 of int end
let () = M617_0.(go [A617; B617 5; C617] (function A617 -> 0 | B617 n -> n + 1 | C617 -> 2) [A617, A617; A617, B617 2; A617, C617; B617 1, A617; B617 1, B617 2; B617 1, C617; C617, A617; C617, B617 2; C617, C617])
let () = M617_1.(go [C617 5; A617 5; B617 5] (function C617 n -> n + 0 | A617 n -> n + 1 | B617 n -> n + 2) [C617 1, C617 2; C617 1, A617 2; C617 1, B617 2; A617 1, C617 2; A617 1, A617 2; A617 1, B617 2; B617 1, C617 2; B617 1, A617 2; B617 1, B617 2])
let () = print_newline ()

module M618_0 = struct type t = A618 | B618 of int | C618 end
module M618_1 = struct type t = C618 | B618 | A618 end
let () = M618_0.(go [A618; B618 5; C618] (function A618 -> 0 | B618 n -> n + 1 | C618 -> 2) [A618, A618; A618, B618 2; B618 1, A618; B618 1, B618 2; B618 1, C618; C618, B618 2; C618, C618])
let () = M618_1.(go [C618; B618; A618] (function C618 -> 0 | B618 -> 1 | A618 -> 2) [C618, C618; C618, B618; B618, C618; B618, B618; B618, A618; A618, B618; A618, A618])
let () = print_newline ()

module M619_0 = struct type t = A619 | B619 of int | C619 end
module M619_1 = struct type t = C619 | B619 | A619 of int end
let () = M619_0.(go [A619; B619 5; C619] (function A619 -> 0 | B619 n -> n + 1 | C619 -> 2) [A619, A619; A619, B619 2; A619, C619; B619 1, A619; B619 1, B619 2; B619 1, C619; C619, A619; C619, B619 2; C619, C619])
let () = M619_1.(go [C619; B619; A619 5] (function C619 -> 0 | B619 -> 1 | A619 n -> n + 2) [C619, C619; C619, B619; C619, A619 2; B619, C619; B619, B619; B619, A619 2; A619 1, C619; A619 1, B619; A619 1, A619 2])
let () = print_newline ()

module M620_0 = struct type t = A620 | B620 of int | C620 end
module M620_1 = struct type t = C620 | B620 of int | A620 end
let () = M620_0.(go [A620; B620 5; C620] (function A620 -> 0 | B620 n -> n + 1 | C620 -> 2) [A620, A620; A620, B620 2; B620 1, A620; B620 1, B620 2; B620 1, C620; C620, B620 2; C620, C620])
let () = M620_1.(go [C620; B620 5; A620] (function C620 -> 0 | B620 n -> n + 1 | A620 -> 2) [C620, C620; C620, B620 2; B620 1, C620; B620 1, B620 2; B620 1, A620; A620, B620 2; A620, A620])
let () = print_newline ()

module M621_0 = struct type t = A621 | B621 of int | C621 end
module M621_1 = struct type t = C621 | B621 of int | A621 of int end
let () = M621_0.(go [A621; B621 5; C621] (function A621 -> 0 | B621 n -> n + 1 | C621 -> 2) [A621, A621; A621, B621 2; A621, C621; B621 1, A621; B621 1, B621 2; B621 1, C621; C621, A621; C621, B621 2; C621, C621])
let () = M621_1.(go [C621; B621 5; A621 5] (function C621 -> 0 | B621 n -> n + 1 | A621 n -> n + 2) [C621, C621; C621, B621 2; C621, A621 2; B621 1, C621; B621 1, B621 2; B621 1, A621 2; A621 1, C621; A621 1, B621 2; A621 1, A621 2])
let () = print_newline ()

module M622_0 = struct type t = A622 | B622 of int | C622 end
module M622_1 = struct type t = C622 of int | B622 | A622 end
let () = M622_0.(go [A622; B622 5; C622] (function A622 -> 0 | B622 n -> n + 1 | C622 -> 2) [A622, A622; A622, B622 2; A622, C622; B622 1, A622; B622 1, B622 2; B622 1, C622; C622, A622; C622, B622 2; C622, C622])
let () = M622_1.(go [C622 5; B622; A622] (function C622 n -> n + 0 | B622 -> 1 | A622 -> 2) [C622 1, C622 2; C622 1, B622; C622 1, A622; B622, C622 2; B622, B622; B622, A622; A622, C622 2; A622, B622; A622, A622])
let () = print_newline ()

module M623_0 = struct type t = A623 | B623 of int | C623 end
module M623_1 = struct type t = C623 of int | B623 | A623 of int end
let () = M623_0.(go [A623; B623 5; C623] (function A623 -> 0 | B623 n -> n + 1 | C623 -> 2) [A623, A623; A623, B623 2; A623, C623; B623 1, A623; B623 1, B623 2; B623 1, C623; C623, A623; C623, B623 2; C623, C623])
let () = M623_1.(go [C623 5; B623; A623 5] (function C623 n -> n + 0 | B623 -> 1 | A623 n -> n + 2) [C623 1, C623 2; C623 1, B623; C623 1, A623 2; B623, C623 2; B623, B623; B623, A623 2; A623 1, C623 2; A623 1, B623; A623 1, A623 2])
let () = print_newline ()

module M624_0 = struct type t = A624 | B624 of int | C624 end
module M624_1 = struct type t = C624 of int | B624 of int | A624 end
let () = M624_0.(go [A624; B624 5; C624] (function A624 -> 0 | B624 n -> n + 1 | C624 -> 2) [A624, A624; A624, B624 2; A624, C624; B624 1, A624; B624 1, B624 2; B624 1, C624; C624, A624; C624, B624 2; C624, C624])
let () = M624_1.(go [C624 5; B624 5; A624] (function C624 n -> n + 0 | B624 n -> n + 1 | A624 -> 2) [C624 1, C624 2; C624 1, B624 2; C624 1, A624; B624 1, C624 2; B624 1, B624 2; B624 1, A624; A624, C624 2; A624, B624 2; A624, A624])
let () = print_newline ()

module M625_0 = struct type t = A625 | B625 of int | C625 end
module M625_1 = struct type t = C625 of int | B625 of int | A625 of int end
let () = M625_0.(go [A625; B625 5; C625] (function A625 -> 0 | B625 n -> n + 1 | C625 -> 2) [A625, A625; A625, B625 2; A625, C625; B625 1, A625; B625 1, B625 2; B625 1, C625; C625, A625; C625, B625 2; C625, C625])
let () = M625_1.(go [C625 5; B625 5; A625 5] (function C625 n -> n + 0 | B625 n -> n + 1 | A625 n -> n + 2) [C625 1, C625 2; C625 1, B625 2; C625 1, A625 2; B625 1, C625 2; B625 1, B625 2; B625 1, A625 2; A625 1, C625 2; A625 1, B625 2; A625 1, A625 2])
let () = print_newline ()

module M626_0 = struct type t = A626 | B626 of int | C626 of int end
module M626_1 = struct type t = A626 end
let () = M626_0.(go [A626; B626 5; C626 5] (function A626 -> 0 | B626 n -> n + 1 | C626 n -> n + 2) [A626, A626; A626, B626 2; A626, C626 2; B626 1, A626; B626 1, B626 2; B626 1, C626 2; C626 1, A626; C626 1, B626 2; C626 1, C626 2])
let () = M626_1.(go [A626] (function A626 -> 0) [A626, A626])
let () = print_newline ()

module M627_0 = struct type t = A627 | B627 of int | C627 of int end
module M627_1 = struct type t = A627 of int end
let () = M627_0.(go [A627; B627 5; C627 5] (function A627 -> 0 | B627 n -> n + 1 | C627 n -> n + 2) [A627, A627; A627, B627 2; A627, C627 2; B627 1, A627; B627 1, B627 2; B627 1, C627 2; C627 1, A627; C627 1, B627 2; C627 1, C627 2])
let () = M627_1.(go [A627 5] (function A627 n -> n + 0) [A627 1, A627 2])
let () = print_newline ()

module M628_0 = struct type t = A628 | B628 of int | C628 of int end
module M628_1 = struct type t = B628 end
let () = M628_0.(go [A628; B628 5; C628 5] (function A628 -> 0 | B628 n -> n + 1 | C628 n -> n + 2) [A628, A628; A628, B628 2; A628, C628 2; B628 1, A628; B628 1, B628 2; B628 1, C628 2; C628 1, A628; C628 1, B628 2; C628 1, C628 2])
let () = M628_1.(go [B628] (function B628 -> 0) [B628, B628])
let () = print_newline ()

module M629_0 = struct type t = A629 | B629 of int | C629 of int end
module M629_1 = struct type t = B629 of int end
let () = M629_0.(go [A629; B629 5; C629 5] (function A629 -> 0 | B629 n -> n + 1 | C629 n -> n + 2) [A629, A629; A629, B629 2; A629, C629 2; B629 1, A629; B629 1, B629 2; B629 1, C629 2; C629 1, A629; C629 1, B629 2; C629 1, C629 2])
let () = M629_1.(go [B629 5] (function B629 n -> n + 0) [B629 1, B629 2])
let () = print_newline ()

module M630_0 = struct type t = A630 | B630 of int | C630 of int end
module M630_1 = struct type t = C630 end
let () = M630_0.(go [A630; B630 5; C630 5] (function A630 -> 0 | B630 n -> n + 1 | C630 n -> n + 2) [A630, A630; A630, B630 2; A630, C630 2; B630 1, A630; B630 1, B630 2; B630 1, C630 2; C630 1, A630; C630 1, B630 2; C630 1, C630 2])
let () = M630_1.(go [C630] (function C630 -> 0) [C630, C630])
let () = print_newline ()

module M631_0 = struct type t = A631 | B631 of int | C631 of int end
module M631_1 = struct type t = C631 of int end
let () = M631_0.(go [A631; B631 5; C631 5] (function A631 -> 0 | B631 n -> n + 1 | C631 n -> n + 2) [A631, A631; A631, B631 2; A631, C631 2; B631 1, A631; B631 1, B631 2; B631 1, C631 2; C631 1, A631; C631 1, B631 2; C631 1, C631 2])
let () = M631_1.(go [C631 5] (function C631 n -> n + 0) [C631 1, C631 2])
let () = print_newline ()

module M632_0 = struct type t = A632 | B632 of int | C632 of int end
module M632_1 = struct type t = A632 | B632 end
let () = M632_0.(go [A632; B632 5; C632 5] (function A632 -> 0 | B632 n -> n + 1 | C632 n -> n + 2) [A632, A632; A632, B632 2; A632, C632 2; B632 1, A632; B632 1, B632 2; B632 1, C632 2; C632 1, A632; C632 1, B632 2; C632 1, C632 2])
let () = M632_1.(go [A632; B632] (function A632 -> 0 | B632 -> 1) [A632, A632; A632, B632; B632, A632; B632, B632])
let () = print_newline ()

module M633_0 = struct type t = A633 | B633 of int | C633 of int end
module M633_1 = struct type t = A633 | B633 of int end
let () = M633_0.(go [A633; B633 5; C633 5] (function A633 -> 0 | B633 n -> n + 1 | C633 n -> n + 2) [A633, A633; A633, B633 2; A633, C633 2; B633 1, A633; B633 1, B633 2; B633 1, C633 2; C633 1, A633; C633 1, B633 2; C633 1, C633 2])
let () = M633_1.(go [A633; B633 5] (function A633 -> 0 | B633 n -> n + 1) [A633, A633; A633, B633 2; B633 1, A633; B633 1, B633 2])
let () = print_newline ()

module M634_0 = struct type t = A634 | B634 of int | C634 of int end
module M634_1 = struct type t = A634 of int | B634 end
let () = M634_0.(go [A634; B634 5; C634 5] (function A634 -> 0 | B634 n -> n + 1 | C634 n -> n + 2) [A634, A634; A634, B634 2; A634, C634 2; B634 1, A634; B634 1, B634 2; B634 1, C634 2; C634 1, A634; C634 1, B634 2; C634 1, C634 2])
let () = M634_1.(go [A634 5; B634] (function A634 n -> n + 0 | B634 -> 1) [A634 1, A634 2; A634 1, B634; B634, A634 2; B634, B634])
let () = print_newline ()

module M635_0 = struct type t = A635 | B635 of int | C635 of int end
module M635_1 = struct type t = A635 of int | B635 of int end
let () = M635_0.(go [A635; B635 5; C635 5] (function A635 -> 0 | B635 n -> n + 1 | C635 n -> n + 2) [A635, A635; A635, B635 2; A635, C635 2; B635 1, A635; B635 1, B635 2; B635 1, C635 2; C635 1, A635; C635 1, B635 2; C635 1, C635 2])
let () = M635_1.(go [A635 5; B635 5] (function A635 n -> n + 0 | B635 n -> n + 1) [A635 1, A635 2; A635 1, B635 2; B635 1, A635 2; B635 1, B635 2])
let () = print_newline ()

module M636_0 = struct type t = A636 | B636 of int | C636 of int end
module M636_1 = struct type t = A636 | C636 end
let () = M636_0.(go [A636; B636 5; C636 5] (function A636 -> 0 | B636 n -> n + 1 | C636 n -> n + 2) [A636, A636; A636, B636 2; A636, C636 2; B636 1, A636; B636 1, B636 2; B636 1, C636 2; C636 1, A636; C636 1, B636 2; C636 1, C636 2])
let () = M636_1.(go [A636; C636] (function A636 -> 0 | C636 -> 1) [A636, A636; A636, C636; C636, A636; C636, C636])
let () = print_newline ()

module M637_0 = struct type t = A637 | B637 of int | C637 of int end
module M637_1 = struct type t = A637 | C637 of int end
let () = M637_0.(go [A637; B637 5; C637 5] (function A637 -> 0 | B637 n -> n + 1 | C637 n -> n + 2) [A637, A637; A637, B637 2; A637, C637 2; B637 1, A637; B637 1, B637 2; B637 1, C637 2; C637 1, A637; C637 1, B637 2; C637 1, C637 2])
let () = M637_1.(go [A637; C637 5] (function A637 -> 0 | C637 n -> n + 1) [A637, A637; A637, C637 2; C637 1, A637; C637 1, C637 2])
let () = print_newline ()

module M638_0 = struct type t = A638 | B638 of int | C638 of int end
module M638_1 = struct type t = A638 of int | C638 end
let () = M638_0.(go [A638; B638 5; C638 5] (function A638 -> 0 | B638 n -> n + 1 | C638 n -> n + 2) [A638, A638; A638, B638 2; A638, C638 2; B638 1, A638; B638 1, B638 2; B638 1, C638 2; C638 1, A638; C638 1, B638 2; C638 1, C638 2])
let () = M638_1.(go [A638 5; C638] (function A638 n -> n + 0 | C638 -> 1) [A638 1, A638 2; A638 1, C638; C638, A638 2; C638, C638])
let () = print_newline ()

module M639_0 = struct type t = A639 | B639 of int | C639 of int end
module M639_1 = struct type t = A639 of int | C639 of int end
let () = M639_0.(go [A639; B639 5; C639 5] (function A639 -> 0 | B639 n -> n + 1 | C639 n -> n + 2) [A639, A639; A639, B639 2; A639, C639 2; B639 1, A639; B639 1, B639 2; B639 1, C639 2; C639 1, A639; C639 1, B639 2; C639 1, C639 2])
let () = M639_1.(go [A639 5; C639 5] (function A639 n -> n + 0 | C639 n -> n + 1) [A639 1, A639 2; A639 1, C639 2; C639 1, A639 2; C639 1, C639 2])
let () = print_newline ()

module M640_0 = struct type t = A640 | B640 of int | C640 of int end
module M640_1 = struct type t = B640 | A640 end
let () = M640_0.(go [A640; B640 5; C640 5] (function A640 -> 0 | B640 n -> n + 1 | C640 n -> n + 2) [A640, A640; A640, B640 2; A640, C640 2; B640 1, A640; B640 1, B640 2; B640 1, C640 2; C640 1, A640; C640 1, B640 2; C640 1, C640 2])
let () = M640_1.(go [B640; A640] (function B640 -> 0 | A640 -> 1) [B640, B640; B640, A640; A640, B640; A640, A640])
let () = print_newline ()

module M641_0 = struct type t = A641 | B641 of int | C641 of int end
module M641_1 = struct type t = B641 | A641 of int end
let () = M641_0.(go [A641; B641 5; C641 5] (function A641 -> 0 | B641 n -> n + 1 | C641 n -> n + 2) [A641, A641; A641, B641 2; A641, C641 2; B641 1, A641; B641 1, B641 2; B641 1, C641 2; C641 1, A641; C641 1, B641 2; C641 1, C641 2])
let () = M641_1.(go [B641; A641 5] (function B641 -> 0 | A641 n -> n + 1) [B641, B641; B641, A641 2; A641 1, B641; A641 1, A641 2])
let () = print_newline ()

module M642_0 = struct type t = A642 | B642 of int | C642 of int end
module M642_1 = struct type t = B642 of int | A642 end
let () = M642_0.(go [A642; B642 5; C642 5] (function A642 -> 0 | B642 n -> n + 1 | C642 n -> n + 2) [A642, A642; A642, B642 2; A642, C642 2; B642 1, A642; B642 1, B642 2; B642 1, C642 2; C642 1, A642; C642 1, B642 2; C642 1, C642 2])
let () = M642_1.(go [B642 5; A642] (function B642 n -> n + 0 | A642 -> 1) [B642 1, B642 2; B642 1, A642; A642, B642 2; A642, A642])
let () = print_newline ()

module M643_0 = struct type t = A643 | B643 of int | C643 of int end
module M643_1 = struct type t = B643 of int | A643 of int end
let () = M643_0.(go [A643; B643 5; C643 5] (function A643 -> 0 | B643 n -> n + 1 | C643 n -> n + 2) [A643, A643; A643, B643 2; A643, C643 2; B643 1, A643; B643 1, B643 2; B643 1, C643 2; C643 1, A643; C643 1, B643 2; C643 1, C643 2])
let () = M643_1.(go [B643 5; A643 5] (function B643 n -> n + 0 | A643 n -> n + 1) [B643 1, B643 2; B643 1, A643 2; A643 1, B643 2; A643 1, A643 2])
let () = print_newline ()

module M644_0 = struct type t = A644 | B644 of int | C644 of int end
module M644_1 = struct type t = B644 | C644 end
let () = M644_0.(go [A644; B644 5; C644 5] (function A644 -> 0 | B644 n -> n + 1 | C644 n -> n + 2) [A644, A644; A644, B644 2; A644, C644 2; B644 1, A644; B644 1, B644 2; B644 1, C644 2; C644 1, A644; C644 1, B644 2; C644 1, C644 2])
let () = M644_1.(go [B644; C644] (function B644 -> 0 | C644 -> 1) [B644, B644; B644, C644; C644, B644; C644, C644])
let () = print_newline ()

module M645_0 = struct type t = A645 | B645 of int | C645 of int end
module M645_1 = struct type t = B645 | C645 of int end
let () = M645_0.(go [A645; B645 5; C645 5] (function A645 -> 0 | B645 n -> n + 1 | C645 n -> n + 2) [A645, A645; A645, B645 2; A645, C645 2; B645 1, A645; B645 1, B645 2; B645 1, C645 2; C645 1, A645; C645 1, B645 2; C645 1, C645 2])
let () = M645_1.(go [B645; C645 5] (function B645 -> 0 | C645 n -> n + 1) [B645, B645; B645, C645 2; C645 1, B645; C645 1, C645 2])
let () = print_newline ()

module M646_0 = struct type t = A646 | B646 of int | C646 of int end
module M646_1 = struct type t = B646 of int | C646 end
let () = M646_0.(go [A646; B646 5; C646 5] (function A646 -> 0 | B646 n -> n + 1 | C646 n -> n + 2) [A646, A646; A646, B646 2; A646, C646 2; B646 1, A646; B646 1, B646 2; B646 1, C646 2; C646 1, A646; C646 1, B646 2; C646 1, C646 2])
let () = M646_1.(go [B646 5; C646] (function B646 n -> n + 0 | C646 -> 1) [B646 1, B646 2; B646 1, C646; C646, B646 2; C646, C646])
let () = print_newline ()

module M647_0 = struct type t = A647 | B647 of int | C647 of int end
module M647_1 = struct type t = B647 of int | C647 of int end
let () = M647_0.(go [A647; B647 5; C647 5] (function A647 -> 0 | B647 n -> n + 1 | C647 n -> n + 2) [A647, A647; A647, B647 2; A647, C647 2; B647 1, A647; B647 1, B647 2; B647 1, C647 2; C647 1, A647; C647 1, B647 2; C647 1, C647 2])
let () = M647_1.(go [B647 5; C647 5] (function B647 n -> n + 0 | C647 n -> n + 1) [B647 1, B647 2; B647 1, C647 2; C647 1, B647 2; C647 1, C647 2])
let () = print_newline ()

module M648_0 = struct type t = A648 | B648 of int | C648 of int end
module M648_1 = struct type t = C648 | A648 end
let () = M648_0.(go [A648; B648 5; C648 5] (function A648 -> 0 | B648 n -> n + 1 | C648 n -> n + 2) [A648, A648; A648, B648 2; A648, C648 2; B648 1, A648; B648 1, B648 2; B648 1, C648 2; C648 1, A648; C648 1, B648 2; C648 1, C648 2])
let () = M648_1.(go [C648; A648] (function C648 -> 0 | A648 -> 1) [C648, C648; C648, A648; A648, C648; A648, A648])
let () = print_newline ()

module M649_0 = struct type t = A649 | B649 of int | C649 of int end
module M649_1 = struct type t = C649 | A649 of int end
let () = M649_0.(go [A649; B649 5; C649 5] (function A649 -> 0 | B649 n -> n + 1 | C649 n -> n + 2) [A649, A649; A649, B649 2; A649, C649 2; B649 1, A649; B649 1, B649 2; B649 1, C649 2; C649 1, A649; C649 1, B649 2; C649 1, C649 2])
let () = M649_1.(go [C649; A649 5] (function C649 -> 0 | A649 n -> n + 1) [C649, C649; C649, A649 2; A649 1, C649; A649 1, A649 2])
let () = print_newline ()

module M650_0 = struct type t = A650 | B650 of int | C650 of int end
module M650_1 = struct type t = C650 of int | A650 end
let () = M650_0.(go [A650; B650 5; C650 5] (function A650 -> 0 | B650 n -> n + 1 | C650 n -> n + 2) [A650, A650; A650, B650 2; A650, C650 2; B650 1, A650; B650 1, B650 2; B650 1, C650 2; C650 1, A650; C650 1, B650 2; C650 1, C650 2])
let () = M650_1.(go [C650 5; A650] (function C650 n -> n + 0 | A650 -> 1) [C650 1, C650 2; C650 1, A650; A650, C650 2; A650, A650])
let () = print_newline ()

module M651_0 = struct type t = A651 | B651 of int | C651 of int end
module M651_1 = struct type t = C651 of int | A651 of int end
let () = M651_0.(go [A651; B651 5; C651 5] (function A651 -> 0 | B651 n -> n + 1 | C651 n -> n + 2) [A651, A651; A651, B651 2; A651, C651 2; B651 1, A651; B651 1, B651 2; B651 1, C651 2; C651 1, A651; C651 1, B651 2; C651 1, C651 2])
let () = M651_1.(go [C651 5; A651 5] (function C651 n -> n + 0 | A651 n -> n + 1) [C651 1, C651 2; C651 1, A651 2; A651 1, C651 2; A651 1, A651 2])
let () = print_newline ()

module M652_0 = struct type t = A652 | B652 of int | C652 of int end
module M652_1 = struct type t = C652 | B652 end
let () = M652_0.(go [A652; B652 5; C652 5] (function A652 -> 0 | B652 n -> n + 1 | C652 n -> n + 2) [A652, A652; A652, B652 2; A652, C652 2; B652 1, A652; B652 1, B652 2; B652 1, C652 2; C652 1, A652; C652 1, B652 2; C652 1, C652 2])
let () = M652_1.(go [C652; B652] (function C652 -> 0 | B652 -> 1) [C652, C652; C652, B652; B652, C652; B652, B652])
let () = print_newline ()

module M653_0 = struct type t = A653 | B653 of int | C653 of int end
module M653_1 = struct type t = C653 | B653 of int end
let () = M653_0.(go [A653; B653 5; C653 5] (function A653 -> 0 | B653 n -> n + 1 | C653 n -> n + 2) [A653, A653; A653, B653 2; A653, C653 2; B653 1, A653; B653 1, B653 2; B653 1, C653 2; C653 1, A653; C653 1, B653 2; C653 1, C653 2])
let () = M653_1.(go [C653; B653 5] (function C653 -> 0 | B653 n -> n + 1) [C653, C653; C653, B653 2; B653 1, C653; B653 1, B653 2])
let () = print_newline ()

module M654_0 = struct type t = A654 | B654 of int | C654 of int end
module M654_1 = struct type t = C654 of int | B654 end
let () = M654_0.(go [A654; B654 5; C654 5] (function A654 -> 0 | B654 n -> n + 1 | C654 n -> n + 2) [A654, A654; A654, B654 2; A654, C654 2; B654 1, A654; B654 1, B654 2; B654 1, C654 2; C654 1, A654; C654 1, B654 2; C654 1, C654 2])
let () = M654_1.(go [C654 5; B654] (function C654 n -> n + 0 | B654 -> 1) [C654 1, C654 2; C654 1, B654; B654, C654 2; B654, B654])
let () = print_newline ()

module M655_0 = struct type t = A655 | B655 of int | C655 of int end
module M655_1 = struct type t = C655 of int | B655 of int end
let () = M655_0.(go [A655; B655 5; C655 5] (function A655 -> 0 | B655 n -> n + 1 | C655 n -> n + 2) [A655, A655; A655, B655 2; A655, C655 2; B655 1, A655; B655 1, B655 2; C655 1, A655; C655 1, C655 2])
let () = M655_1.(go [C655 5; B655 5] (function C655 n -> n + 0 | B655 n -> n + 1) [C655 1, C655 2; B655 1, B655 2])
let () = print_newline ()

module M656_0 = struct type t = A656 | B656 of int | C656 of int end
module M656_1 = struct type t = A656 | B656 | C656 end
let () = M656_0.(go [A656; B656 5; C656 5] (function A656 -> 0 | B656 n -> n + 1 | C656 n -> n + 2) [A656, A656; A656, B656 2; A656, C656 2; B656 1, A656; B656 1, B656 2; B656 1, C656 2; C656 1, A656; C656 1, B656 2; C656 1, C656 2])
let () = M656_1.(go [A656; B656; C656] (function A656 -> 0 | B656 -> 1 | C656 -> 2) [A656, A656; A656, B656; A656, C656; B656, A656; B656, B656; B656, C656; C656, A656; C656, B656; C656, C656])
let () = print_newline ()

module M657_0 = struct type t = A657 | B657 of int | C657 of int end
module M657_1 = struct type t = A657 | B657 | C657 of int end
let () = M657_0.(go [A657; B657 5; C657 5] (function A657 -> 0 | B657 n -> n + 1 | C657 n -> n + 2) [A657, A657; A657, B657 2; A657, C657 2; B657 1, A657; B657 1, B657 2; B657 1, C657 2; C657 1, A657; C657 1, B657 2; C657 1, C657 2])
let () = M657_1.(go [A657; B657; C657 5] (function A657 -> 0 | B657 -> 1 | C657 n -> n + 2) [A657, A657; A657, B657; A657, C657 2; B657, A657; B657, B657; B657, C657 2; C657 1, A657; C657 1, B657; C657 1, C657 2])
let () = print_newline ()

module M658_0 = struct type t = A658 | B658 of int | C658 of int end
module M658_1 = struct type t = A658 | B658 of int | C658 end
let () = M658_0.(go [A658; B658 5; C658 5] (function A658 -> 0 | B658 n -> n + 1 | C658 n -> n + 2) [A658, A658; A658, B658 2; A658, C658 2; B658 1, A658; B658 1, B658 2; B658 1, C658 2; C658 1, A658; C658 1, B658 2; C658 1, C658 2])
let () = M658_1.(go [A658; B658 5; C658] (function A658 -> 0 | B658 n -> n + 1 | C658 -> 2) [A658, A658; A658, B658 2; A658, C658; B658 1, A658; B658 1, B658 2; B658 1, C658; C658, A658; C658, B658 2; C658, C658])
let () = print_newline ()

module M659_0 = struct type t = A659 | B659 of int | C659 of int end
module M659_1 = struct type t = A659 | B659 of int | C659 of int end
let () = M659_0.(go [A659; B659 5; C659 5] (function A659 -> 0 | B659 n -> n + 1 | C659 n -> n + 2) [A659, A659; A659, B659 2; A659, C659 2; B659 1, A659; B659 1, B659 2; B659 1, C659 2; C659 1, A659; C659 1, B659 2; C659 1, C659 2])
let () = M659_1.(go [A659; B659 5; C659 5] (function A659 -> 0 | B659 n -> n + 1 | C659 n -> n + 2) [A659, A659; A659, B659 2; A659, C659 2; B659 1, A659; B659 1, B659 2; B659 1, C659 2; C659 1, A659; C659 1, B659 2; C659 1, C659 2])
let () = print_newline ()

module M660_0 = struct type t = A660 | B660 of int | C660 of int end
module M660_1 = struct type t = A660 of int | B660 | C660 end
let () = M660_0.(go [A660; B660 5; C660 5] (function A660 -> 0 | B660 n -> n + 1 | C660 n -> n + 2) [A660, A660; A660, B660 2; A660, C660 2; B660 1, A660; B660 1, B660 2; B660 1, C660 2; C660 1, A660; C660 1, B660 2; C660 1, C660 2])
let () = M660_1.(go [A660 5; B660; C660] (function A660 n -> n + 0 | B660 -> 1 | C660 -> 2) [A660 1, A660 2; A660 1, B660; A660 1, C660; B660, A660 2; B660, B660; B660, C660; C660, A660 2; C660, B660; C660, C660])
let () = print_newline ()

module M661_0 = struct type t = A661 | B661 of int | C661 of int end
module M661_1 = struct type t = A661 of int | B661 | C661 of int end
let () = M661_0.(go [A661; B661 5; C661 5] (function A661 -> 0 | B661 n -> n + 1 | C661 n -> n + 2) [A661, A661; A661, B661 2; A661, C661 2; B661 1, A661; B661 1, B661 2; B661 1, C661 2; C661 1, A661; C661 1, B661 2; C661 1, C661 2])
let () = M661_1.(go [A661 5; B661; C661 5] (function A661 n -> n + 0 | B661 -> 1 | C661 n -> n + 2) [A661 1, A661 2; A661 1, B661; A661 1, C661 2; B661, A661 2; B661, B661; B661, C661 2; C661 1, A661 2; C661 1, B661; C661 1, C661 2])
let () = print_newline ()

module M662_0 = struct type t = A662 | B662 of int | C662 of int end
module M662_1 = struct type t = A662 of int | B662 of int | C662 end
let () = M662_0.(go [A662; B662 5; C662 5] (function A662 -> 0 | B662 n -> n + 1 | C662 n -> n + 2) [A662, A662; A662, B662 2; A662, C662 2; B662 1, A662; B662 1, B662 2; B662 1, C662 2; C662 1, A662; C662 1, B662 2; C662 1, C662 2])
let () = M662_1.(go [A662 5; B662 5; C662] (function A662 n -> n + 0 | B662 n -> n + 1 | C662 -> 2) [A662 1, A662 2; A662 1, B662 2; A662 1, C662; B662 1, A662 2; B662 1, B662 2; B662 1, C662; C662, A662 2; C662, B662 2; C662, C662])
let () = print_newline ()

module M663_0 = struct type t = A663 | B663 of int | C663 of int end
module M663_1 = struct type t = A663 of int | B663 of int | C663 of int end
let () = M663_0.(go [A663; B663 5; C663 5] (function A663 -> 0 | B663 n -> n + 1 | C663 n -> n + 2) [A663, A663; A663, B663 2; A663, C663 2; B663 1, A663; B663 1, B663 2; B663 1, C663 2; C663 1, A663; C663 1, B663 2; C663 1, C663 2])
let () = M663_1.(go [A663 5; B663 5; C663 5] (function A663 n -> n + 0 | B663 n -> n + 1 | C663 n -> n + 2) [A663 1, A663 2; A663 1, B663 2; A663 1, C663 2; B663 1, A663 2; B663 1, B663 2; B663 1, C663 2; C663 1, A663 2; C663 1, B663 2; C663 1, C663 2])
let () = print_newline ()

module M664_0 = struct type t = A664 | B664 of int | C664 of int end
module M664_1 = struct type t = A664 | C664 | B664 end
let () = M664_0.(go [A664; B664 5; C664 5] (function A664 -> 0 | B664 n -> n + 1 | C664 n -> n + 2) [A664, A664; A664, B664 2; A664, C664 2; B664 1, A664; B664 1, B664 2; B664 1, C664 2; C664 1, A664; C664 1, B664 2; C664 1, C664 2])
let () = M664_1.(go [A664; C664; B664] (function A664 -> 0 | C664 -> 1 | B664 -> 2) [A664, A664; A664, C664; A664, B664; C664, A664; C664, C664; C664, B664; B664, A664; B664, C664; B664, B664])
let () = print_newline ()

module M665_0 = struct type t = A665 | B665 of int | C665 of int end
module M665_1 = struct type t = A665 | C665 | B665 of int end
let () = M665_0.(go [A665; B665 5; C665 5] (function A665 -> 0 | B665 n -> n + 1 | C665 n -> n + 2) [A665, A665; A665, B665 2; A665, C665 2; B665 1, A665; B665 1, B665 2; B665 1, C665 2; C665 1, A665; C665 1, B665 2; C665 1, C665 2])
let () = M665_1.(go [A665; C665; B665 5] (function A665 -> 0 | C665 -> 1 | B665 n -> n + 2) [A665, A665; A665, C665; A665, B665 2; C665, A665; C665, C665; C665, B665 2; B665 1, A665; B665 1, C665; B665 1, B665 2])
let () = print_newline ()

module M666_0 = struct type t = A666 | B666 of int | C666 of int end
module M666_1 = struct type t = A666 | C666 of int | B666 end
let () = M666_0.(go [A666; B666 5; C666 5] (function A666 -> 0 | B666 n -> n + 1 | C666 n -> n + 2) [A666, A666; A666, B666 2; A666, C666 2; B666 1, A666; B666 1, B666 2; B666 1, C666 2; C666 1, A666; C666 1, B666 2; C666 1, C666 2])
let () = M666_1.(go [A666; C666 5; B666] (function A666 -> 0 | C666 n -> n + 1 | B666 -> 2) [A666, A666; A666, C666 2; A666, B666; C666 1, A666; C666 1, C666 2; C666 1, B666; B666, A666; B666, C666 2; B666, B666])
let () = print_newline ()

module M667_0 = struct type t = A667 | B667 of int | C667 of int end
module M667_1 = struct type t = A667 | C667 of int | B667 of int end
let () = M667_0.(go [A667; B667 5; C667 5] (function A667 -> 0 | B667 n -> n + 1 | C667 n -> n + 2) [A667, A667; A667, B667 2; A667, C667 2; B667 1, A667; B667 1, B667 2; C667 1, A667; C667 1, C667 2])
let () = M667_1.(go [A667; C667 5; B667 5] (function A667 -> 0 | C667 n -> n + 1 | B667 n -> n + 2) [A667, A667; A667, C667 2; A667, B667 2; C667 1, A667; C667 1, C667 2; B667 1, A667; B667 1, B667 2])
let () = print_newline ()

module M668_0 = struct type t = A668 | B668 of int | C668 of int end
module M668_1 = struct type t = A668 of int | C668 | B668 end
let () = M668_0.(go [A668; B668 5; C668 5] (function A668 -> 0 | B668 n -> n + 1 | C668 n -> n + 2) [A668, A668; A668, B668 2; A668, C668 2; B668 1, A668; B668 1, B668 2; B668 1, C668 2; C668 1, A668; C668 1, B668 2; C668 1, C668 2])
let () = M668_1.(go [A668 5; C668; B668] (function A668 n -> n + 0 | C668 -> 1 | B668 -> 2) [A668 1, A668 2; A668 1, C668; A668 1, B668; C668, A668 2; C668, C668; C668, B668; B668, A668 2; B668, C668; B668, B668])
let () = print_newline ()

module M669_0 = struct type t = A669 | B669 of int | C669 of int end
module M669_1 = struct type t = A669 of int | C669 | B669 of int end
let () = M669_0.(go [A669; B669 5; C669 5] (function A669 -> 0 | B669 n -> n + 1 | C669 n -> n + 2) [A669, A669; A669, B669 2; A669, C669 2; B669 1, A669; B669 1, B669 2; B669 1, C669 2; C669 1, A669; C669 1, B669 2; C669 1, C669 2])
let () = M669_1.(go [A669 5; C669; B669 5] (function A669 n -> n + 0 | C669 -> 1 | B669 n -> n + 2) [A669 1, A669 2; A669 1, C669; A669 1, B669 2; C669, A669 2; C669, C669; C669, B669 2; B669 1, A669 2; B669 1, C669; B669 1, B669 2])
let () = print_newline ()

module M670_0 = struct type t = A670 | B670 of int | C670 of int end
module M670_1 = struct type t = A670 of int | C670 of int | B670 end
let () = M670_0.(go [A670; B670 5; C670 5] (function A670 -> 0 | B670 n -> n + 1 | C670 n -> n + 2) [A670, A670; A670, B670 2; A670, C670 2; B670 1, A670; B670 1, B670 2; B670 1, C670 2; C670 1, A670; C670 1, B670 2; C670 1, C670 2])
let () = M670_1.(go [A670 5; C670 5; B670] (function A670 n -> n + 0 | C670 n -> n + 1 | B670 -> 2) [A670 1, A670 2; A670 1, C670 2; A670 1, B670; C670 1, A670 2; C670 1, C670 2; C670 1, B670; B670, A670 2; B670, C670 2; B670, B670])
let () = print_newline ()

module M671_0 = struct type t = A671 | B671 of int | C671 of int end
module M671_1 = struct type t = A671 of int | C671 of int | B671 of int end
let () = M671_0.(go [A671; B671 5; C671 5] (function A671 -> 0 | B671 n -> n + 1 | C671 n -> n + 2) [A671, A671; A671, B671 2; A671, C671 2; B671 1, A671; B671 1, B671 2; C671 1, A671; C671 1, C671 2])
let () = M671_1.(go [A671 5; C671 5; B671 5] (function A671 n -> n + 0 | C671 n -> n + 1 | B671 n -> n + 2) [A671 1, A671 2; A671 1, C671 2; A671 1, B671 2; C671 1, A671 2; C671 1, C671 2; B671 1, A671 2; B671 1, B671 2])
let () = print_newline ()

module M672_0 = struct type t = A672 | B672 of int | C672 of int end
module M672_1 = struct type t = B672 | A672 | C672 end
let () = M672_0.(go [A672; B672 5; C672 5] (function A672 -> 0 | B672 n -> n + 1 | C672 n -> n + 2) [A672, A672; A672, B672 2; A672, C672 2; B672 1, A672; B672 1, B672 2; B672 1, C672 2; C672 1, A672; C672 1, B672 2; C672 1, C672 2])
let () = M672_1.(go [B672; A672; C672] (function B672 -> 0 | A672 -> 1 | C672 -> 2) [B672, B672; B672, A672; B672, C672; A672, B672; A672, A672; A672, C672; C672, B672; C672, A672; C672, C672])
let () = print_newline ()

module M673_0 = struct type t = A673 | B673 of int | C673 of int end
module M673_1 = struct type t = B673 | A673 | C673 of int end
let () = M673_0.(go [A673; B673 5; C673 5] (function A673 -> 0 | B673 n -> n + 1 | C673 n -> n + 2) [A673, A673; A673, B673 2; A673, C673 2; B673 1, A673; B673 1, B673 2; B673 1, C673 2; C673 1, A673; C673 1, B673 2; C673 1, C673 2])
let () = M673_1.(go [B673; A673; C673 5] (function B673 -> 0 | A673 -> 1 | C673 n -> n + 2) [B673, B673; B673, A673; B673, C673 2; A673, B673; A673, A673; A673, C673 2; C673 1, B673; C673 1, A673; C673 1, C673 2])
let () = print_newline ()

module M674_0 = struct type t = A674 | B674 of int | C674 of int end
module M674_1 = struct type t = B674 | A674 of int | C674 end
let () = M674_0.(go [A674; B674 5; C674 5] (function A674 -> 0 | B674 n -> n + 1 | C674 n -> n + 2) [A674, A674; A674, B674 2; A674, C674 2; B674 1, A674; B674 1, B674 2; B674 1, C674 2; C674 1, A674; C674 1, B674 2; C674 1, C674 2])
let () = M674_1.(go [B674; A674 5; C674] (function B674 -> 0 | A674 n -> n + 1 | C674 -> 2) [B674, B674; B674, A674 2; B674, C674; A674 1, B674; A674 1, A674 2; A674 1, C674; C674, B674; C674, A674 2; C674, C674])
let () = print_newline ()

module M675_0 = struct type t = A675 | B675 of int | C675 of int end
module M675_1 = struct type t = B675 | A675 of int | C675 of int end
let () = M675_0.(go [A675; B675 5; C675 5] (function A675 -> 0 | B675 n -> n + 1 | C675 n -> n + 2) [A675, A675; A675, B675 2; A675, C675 2; B675 1, A675; B675 1, B675 2; B675 1, C675 2; C675 1, A675; C675 1, B675 2; C675 1, C675 2])
let () = M675_1.(go [B675; A675 5; C675 5] (function B675 -> 0 | A675 n -> n + 1 | C675 n -> n + 2) [B675, B675; B675, A675 2; B675, C675 2; A675 1, B675; A675 1, A675 2; A675 1, C675 2; C675 1, B675; C675 1, A675 2; C675 1, C675 2])
let () = print_newline ()

module M676_0 = struct type t = A676 | B676 of int | C676 of int end
module M676_1 = struct type t = B676 of int | A676 | C676 end
let () = M676_0.(go [A676; B676 5; C676 5] (function A676 -> 0 | B676 n -> n + 1 | C676 n -> n + 2) [A676, A676; A676, B676 2; A676, C676 2; B676 1, A676; B676 1, B676 2; B676 1, C676 2; C676 1, A676; C676 1, B676 2; C676 1, C676 2])
let () = M676_1.(go [B676 5; A676; C676] (function B676 n -> n + 0 | A676 -> 1 | C676 -> 2) [B676 1, B676 2; B676 1, A676; B676 1, C676; A676, B676 2; A676, A676; A676, C676; C676, B676 2; C676, A676; C676, C676])
let () = print_newline ()

module M677_0 = struct type t = A677 | B677 of int | C677 of int end
module M677_1 = struct type t = B677 of int | A677 | C677 of int end
let () = M677_0.(go [A677; B677 5; C677 5] (function A677 -> 0 | B677 n -> n + 1 | C677 n -> n + 2) [A677, A677; A677, B677 2; A677, C677 2; B677 1, A677; B677 1, B677 2; B677 1, C677 2; C677 1, A677; C677 1, B677 2; C677 1, C677 2])
let () = M677_1.(go [B677 5; A677; C677 5] (function B677 n -> n + 0 | A677 -> 1 | C677 n -> n + 2) [B677 1, B677 2; B677 1, A677; B677 1, C677 2; A677, B677 2; A677, A677; A677, C677 2; C677 1, B677 2; C677 1, A677; C677 1, C677 2])
let () = print_newline ()

module M678_0 = struct type t = A678 | B678 of int | C678 of int end
module M678_1 = struct type t = B678 of int | A678 of int | C678 end
let () = M678_0.(go [A678; B678 5; C678 5] (function A678 -> 0 | B678 n -> n + 1 | C678 n -> n + 2) [A678, A678; A678, B678 2; A678, C678 2; B678 1, A678; B678 1, B678 2; B678 1, C678 2; C678 1, A678; C678 1, B678 2; C678 1, C678 2])
let () = M678_1.(go [B678 5; A678 5; C678] (function B678 n -> n + 0 | A678 n -> n + 1 | C678 -> 2) [B678 1, B678 2; B678 1, A678 2; B678 1, C678; A678 1, B678 2; A678 1, A678 2; A678 1, C678; C678, B678 2; C678, A678 2; C678, C678])
let () = print_newline ()

module M679_0 = struct type t = A679 | B679 of int | C679 of int end
module M679_1 = struct type t = B679 of int | A679 of int | C679 of int end
let () = M679_0.(go [A679; B679 5; C679 5] (function A679 -> 0 | B679 n -> n + 1 | C679 n -> n + 2) [A679, A679; A679, B679 2; A679, C679 2; B679 1, A679; B679 1, B679 2; B679 1, C679 2; C679 1, A679; C679 1, B679 2; C679 1, C679 2])
let () = M679_1.(go [B679 5; A679 5; C679 5] (function B679 n -> n + 0 | A679 n -> n + 1 | C679 n -> n + 2) [B679 1, B679 2; B679 1, A679 2; B679 1, C679 2; A679 1, B679 2; A679 1, A679 2; A679 1, C679 2; C679 1, B679 2; C679 1, A679 2; C679 1, C679 2])
let () = print_newline ()

module M680_0 = struct type t = A680 | B680 of int | C680 of int end
module M680_1 = struct type t = B680 | C680 | A680 end
let () = M680_0.(go [A680; B680 5; C680 5] (function A680 -> 0 | B680 n -> n + 1 | C680 n -> n + 2) [A680, A680; A680, B680 2; A680, C680 2; B680 1, A680; B680 1, B680 2; B680 1, C680 2; C680 1, A680; C680 1, B680 2; C680 1, C680 2])
let () = M680_1.(go [B680; C680; A680] (function B680 -> 0 | C680 -> 1 | A680 -> 2) [B680, B680; B680, C680; B680, A680; C680, B680; C680, C680; C680, A680; A680, B680; A680, C680; A680, A680])
let () = print_newline ()

module M681_0 = struct type t = A681 | B681 of int | C681 of int end
module M681_1 = struct type t = B681 | C681 | A681 of int end
let () = M681_0.(go [A681; B681 5; C681 5] (function A681 -> 0 | B681 n -> n + 1 | C681 n -> n + 2) [A681, A681; A681, B681 2; A681, C681 2; B681 1, A681; B681 1, B681 2; B681 1, C681 2; C681 1, A681; C681 1, B681 2; C681 1, C681 2])
let () = M681_1.(go [B681; C681; A681 5] (function B681 -> 0 | C681 -> 1 | A681 n -> n + 2) [B681, B681; B681, C681; B681, A681 2; C681, B681; C681, C681; C681, A681 2; A681 1, B681; A681 1, C681; A681 1, A681 2])
let () = print_newline ()

module M682_0 = struct type t = A682 | B682 of int | C682 of int end
module M682_1 = struct type t = B682 | C682 of int | A682 end
let () = M682_0.(go [A682; B682 5; C682 5] (function A682 -> 0 | B682 n -> n + 1 | C682 n -> n + 2) [A682, A682; A682, B682 2; A682, C682 2; B682 1, A682; B682 1, B682 2; B682 1, C682 2; C682 1, A682; C682 1, B682 2; C682 1, C682 2])
let () = M682_1.(go [B682; C682 5; A682] (function B682 -> 0 | C682 n -> n + 1 | A682 -> 2) [B682, B682; B682, C682 2; B682, A682; C682 1, B682; C682 1, C682 2; C682 1, A682; A682, B682; A682, C682 2; A682, A682])
let () = print_newline ()

module M683_0 = struct type t = A683 | B683 of int | C683 of int end
module M683_1 = struct type t = B683 | C683 of int | A683 of int end
let () = M683_0.(go [A683; B683 5; C683 5] (function A683 -> 0 | B683 n -> n + 1 | C683 n -> n + 2) [A683, A683; A683, B683 2; A683, C683 2; B683 1, A683; B683 1, B683 2; B683 1, C683 2; C683 1, A683; C683 1, B683 2; C683 1, C683 2])
let () = M683_1.(go [B683; C683 5; A683 5] (function B683 -> 0 | C683 n -> n + 1 | A683 n -> n + 2) [B683, B683; B683, C683 2; B683, A683 2; C683 1, B683; C683 1, C683 2; C683 1, A683 2; A683 1, B683; A683 1, C683 2; A683 1, A683 2])
let () = print_newline ()

module M684_0 = struct type t = A684 | B684 of int | C684 of int end
module M684_1 = struct type t = B684 of int | C684 | A684 end
let () = M684_0.(go [A684; B684 5; C684 5] (function A684 -> 0 | B684 n -> n + 1 | C684 n -> n + 2) [A684, A684; A684, B684 2; A684, C684 2; B684 1, A684; B684 1, B684 2; B684 1, C684 2; C684 1, A684; C684 1, B684 2; C684 1, C684 2])
let () = M684_1.(go [B684 5; C684; A684] (function B684 n -> n + 0 | C684 -> 1 | A684 -> 2) [B684 1, B684 2; B684 1, C684; B684 1, A684; C684, B684 2; C684, C684; C684, A684; A684, B684 2; A684, C684; A684, A684])
let () = print_newline ()

module M685_0 = struct type t = A685 | B685 of int | C685 of int end
module M685_1 = struct type t = B685 of int | C685 | A685 of int end
let () = M685_0.(go [A685; B685 5; C685 5] (function A685 -> 0 | B685 n -> n + 1 | C685 n -> n + 2) [A685, A685; A685, B685 2; A685, C685 2; B685 1, A685; B685 1, B685 2; B685 1, C685 2; C685 1, A685; C685 1, B685 2; C685 1, C685 2])
let () = M685_1.(go [B685 5; C685; A685 5] (function B685 n -> n + 0 | C685 -> 1 | A685 n -> n + 2) [B685 1, B685 2; B685 1, C685; B685 1, A685 2; C685, B685 2; C685, C685; C685, A685 2; A685 1, B685 2; A685 1, C685; A685 1, A685 2])
let () = print_newline ()

module M686_0 = struct type t = A686 | B686 of int | C686 of int end
module M686_1 = struct type t = B686 of int | C686 of int | A686 end
let () = M686_0.(go [A686; B686 5; C686 5] (function A686 -> 0 | B686 n -> n + 1 | C686 n -> n + 2) [A686, A686; A686, B686 2; A686, C686 2; B686 1, A686; B686 1, B686 2; B686 1, C686 2; C686 1, A686; C686 1, B686 2; C686 1, C686 2])
let () = M686_1.(go [B686 5; C686 5; A686] (function B686 n -> n + 0 | C686 n -> n + 1 | A686 -> 2) [B686 1, B686 2; B686 1, C686 2; B686 1, A686; C686 1, B686 2; C686 1, C686 2; C686 1, A686; A686, B686 2; A686, C686 2; A686, A686])
let () = print_newline ()

module M687_0 = struct type t = A687 | B687 of int | C687 of int end
module M687_1 = struct type t = B687 of int | C687 of int | A687 of int end
let () = M687_0.(go [A687; B687 5; C687 5] (function A687 -> 0 | B687 n -> n + 1 | C687 n -> n + 2) [A687, A687; A687, B687 2; A687, C687 2; B687 1, A687; B687 1, B687 2; B687 1, C687 2; C687 1, A687; C687 1, B687 2; C687 1, C687 2])
let () = M687_1.(go [B687 5; C687 5; A687 5] (function B687 n -> n + 0 | C687 n -> n + 1 | A687 n -> n + 2) [B687 1, B687 2; B687 1, C687 2; B687 1, A687 2; C687 1, B687 2; C687 1, C687 2; C687 1, A687 2; A687 1, B687 2; A687 1, C687 2; A687 1, A687 2])
let () = print_newline ()

module M688_0 = struct type t = A688 | B688 of int | C688 of int end
module M688_1 = struct type t = C688 | A688 | B688 end
let () = M688_0.(go [A688; B688 5; C688 5] (function A688 -> 0 | B688 n -> n + 1 | C688 n -> n + 2) [A688, A688; A688, B688 2; A688, C688 2; B688 1, A688; B688 1, B688 2; B688 1, C688 2; C688 1, A688; C688 1, B688 2; C688 1, C688 2])
let () = M688_1.(go [C688; A688; B688] (function C688 -> 0 | A688 -> 1 | B688 -> 2) [C688, C688; C688, A688; C688, B688; A688, C688; A688, A688; A688, B688; B688, C688; B688, A688; B688, B688])
let () = print_newline ()

module M689_0 = struct type t = A689 | B689 of int | C689 of int end
module M689_1 = struct type t = C689 | A689 | B689 of int end
let () = M689_0.(go [A689; B689 5; C689 5] (function A689 -> 0 | B689 n -> n + 1 | C689 n -> n + 2) [A689, A689; A689, B689 2; A689, C689 2; B689 1, A689; B689 1, B689 2; B689 1, C689 2; C689 1, A689; C689 1, B689 2; C689 1, C689 2])
let () = M689_1.(go [C689; A689; B689 5] (function C689 -> 0 | A689 -> 1 | B689 n -> n + 2) [C689, C689; C689, A689; C689, B689 2; A689, C689; A689, A689; A689, B689 2; B689 1, C689; B689 1, A689; B689 1, B689 2])
let () = print_newline ()

module M690_0 = struct type t = A690 | B690 of int | C690 of int end
module M690_1 = struct type t = C690 | A690 of int | B690 end
let () = M690_0.(go [A690; B690 5; C690 5] (function A690 -> 0 | B690 n -> n + 1 | C690 n -> n + 2) [A690, A690; A690, B690 2; A690, C690 2; B690 1, A690; B690 1, B690 2; B690 1, C690 2; C690 1, A690; C690 1, B690 2; C690 1, C690 2])
let () = M690_1.(go [C690; A690 5; B690] (function C690 -> 0 | A690 n -> n + 1 | B690 -> 2) [C690, C690; C690, A690 2; C690, B690; A690 1, C690; A690 1, A690 2; A690 1, B690; B690, C690; B690, A690 2; B690, B690])
let () = print_newline ()

module M691_0 = struct type t = A691 | B691 of int | C691 of int end
module M691_1 = struct type t = C691 | A691 of int | B691 of int end
let () = M691_0.(go [A691; B691 5; C691 5] (function A691 -> 0 | B691 n -> n + 1 | C691 n -> n + 2) [A691, A691; A691, B691 2; A691, C691 2; B691 1, A691; B691 1, B691 2; B691 1, C691 2; C691 1, A691; C691 1, B691 2; C691 1, C691 2])
let () = M691_1.(go [C691; A691 5; B691 5] (function C691 -> 0 | A691 n -> n + 1 | B691 n -> n + 2) [C691, C691; C691, A691 2; C691, B691 2; A691 1, C691; A691 1, A691 2; A691 1, B691 2; B691 1, C691; B691 1, A691 2; B691 1, B691 2])
let () = print_newline ()

module M692_0 = struct type t = A692 | B692 of int | C692 of int end
module M692_1 = struct type t = C692 of int | A692 | B692 end
let () = M692_0.(go [A692; B692 5; C692 5] (function A692 -> 0 | B692 n -> n + 1 | C692 n -> n + 2) [A692, A692; A692, B692 2; A692, C692 2; B692 1, A692; B692 1, B692 2; B692 1, C692 2; C692 1, A692; C692 1, B692 2; C692 1, C692 2])
let () = M692_1.(go [C692 5; A692; B692] (function C692 n -> n + 0 | A692 -> 1 | B692 -> 2) [C692 1, C692 2; C692 1, A692; C692 1, B692; A692, C692 2; A692, A692; A692, B692; B692, C692 2; B692, A692; B692, B692])
let () = print_newline ()

module M693_0 = struct type t = A693 | B693 of int | C693 of int end
module M693_1 = struct type t = C693 of int | A693 | B693 of int end
let () = M693_0.(go [A693; B693 5; C693 5] (function A693 -> 0 | B693 n -> n + 1 | C693 n -> n + 2) [A693, A693; A693, B693 2; A693, C693 2; B693 1, A693; B693 1, B693 2; C693 1, A693; C693 1, C693 2])
let () = M693_1.(go [C693 5; A693; B693 5] (function C693 n -> n + 0 | A693 -> 1 | B693 n -> n + 2) [C693 1, C693 2; C693 1, A693; A693, C693 2; A693, A693; A693, B693 2; B693 1, A693; B693 1, B693 2])
let () = print_newline ()

module M694_0 = struct type t = A694 | B694 of int | C694 of int end
module M694_1 = struct type t = C694 of int | A694 of int | B694 end
let () = M694_0.(go [A694; B694 5; C694 5] (function A694 -> 0 | B694 n -> n + 1 | C694 n -> n + 2) [A694, A694; A694, B694 2; A694, C694 2; B694 1, A694; B694 1, B694 2; B694 1, C694 2; C694 1, A694; C694 1, B694 2; C694 1, C694 2])
let () = M694_1.(go [C694 5; A694 5; B694] (function C694 n -> n + 0 | A694 n -> n + 1 | B694 -> 2) [C694 1, C694 2; C694 1, A694 2; C694 1, B694; A694 1, C694 2; A694 1, A694 2; A694 1, B694; B694, C694 2; B694, A694 2; B694, B694])
let () = print_newline ()

module M695_0 = struct type t = A695 | B695 of int | C695 of int end
module M695_1 = struct type t = C695 of int | A695 of int | B695 of int end
let () = M695_0.(go [A695; B695 5; C695 5] (function A695 -> 0 | B695 n -> n + 1 | C695 n -> n + 2) [A695, A695; A695, B695 2; A695, C695 2; B695 1, A695; B695 1, B695 2; C695 1, A695; C695 1, C695 2])
let () = M695_1.(go [C695 5; A695 5; B695 5] (function C695 n -> n + 0 | A695 n -> n + 1 | B695 n -> n + 2) [C695 1, C695 2; C695 1, A695 2; A695 1, C695 2; A695 1, A695 2; A695 1, B695 2; B695 1, A695 2; B695 1, B695 2])
let () = print_newline ()

module M696_0 = struct type t = A696 | B696 of int | C696 of int end
module M696_1 = struct type t = C696 | B696 | A696 end
let () = M696_0.(go [A696; B696 5; C696 5] (function A696 -> 0 | B696 n -> n + 1 | C696 n -> n + 2) [A696, A696; A696, B696 2; A696, C696 2; B696 1, A696; B696 1, B696 2; B696 1, C696 2; C696 1, A696; C696 1, B696 2; C696 1, C696 2])
let () = M696_1.(go [C696; B696; A696] (function C696 -> 0 | B696 -> 1 | A696 -> 2) [C696, C696; C696, B696; C696, A696; B696, C696; B696, B696; B696, A696; A696, C696; A696, B696; A696, A696])
let () = print_newline ()

module M697_0 = struct type t = A697 | B697 of int | C697 of int end
module M697_1 = struct type t = C697 | B697 | A697 of int end
let () = M697_0.(go [A697; B697 5; C697 5] (function A697 -> 0 | B697 n -> n + 1 | C697 n -> n + 2) [A697, A697; A697, B697 2; A697, C697 2; B697 1, A697; B697 1, B697 2; B697 1, C697 2; C697 1, A697; C697 1, B697 2; C697 1, C697 2])
let () = M697_1.(go [C697; B697; A697 5] (function C697 -> 0 | B697 -> 1 | A697 n -> n + 2) [C697, C697; C697, B697; C697, A697 2; B697, C697; B697, B697; B697, A697 2; A697 1, C697; A697 1, B697; A697 1, A697 2])
let () = print_newline ()

module M698_0 = struct type t = A698 | B698 of int | C698 of int end
module M698_1 = struct type t = C698 | B698 of int | A698 end
let () = M698_0.(go [A698; B698 5; C698 5] (function A698 -> 0 | B698 n -> n + 1 | C698 n -> n + 2) [A698, A698; A698, B698 2; A698, C698 2; B698 1, A698; B698 1, B698 2; B698 1, C698 2; C698 1, A698; C698 1, B698 2; C698 1, C698 2])
let () = M698_1.(go [C698; B698 5; A698] (function C698 -> 0 | B698 n -> n + 1 | A698 -> 2) [C698, C698; C698, B698 2; C698, A698; B698 1, C698; B698 1, B698 2; B698 1, A698; A698, C698; A698, B698 2; A698, A698])
let () = print_newline ()

module M699_0 = struct type t = A699 | B699 of int | C699 of int end
module M699_1 = struct type t = C699 | B699 of int | A699 of int end
let () = M699_0.(go [A699; B699 5; C699 5] (function A699 -> 0 | B699 n -> n + 1 | C699 n -> n + 2) [A699, A699; A699, B699 2; A699, C699 2; B699 1, A699; B699 1, B699 2; B699 1, C699 2; C699 1, A699; C699 1, B699 2; C699 1, C699 2])
let () = M699_1.(go [C699; B699 5; A699 5] (function C699 -> 0 | B699 n -> n + 1 | A699 n -> n + 2) [C699, C699; C699, B699 2; C699, A699 2; B699 1, C699; B699 1, B699 2; B699 1, A699 2; A699 1, C699; A699 1, B699 2; A699 1, A699 2])
let () = print_newline ()

module M700_0 = struct type t = A700 | B700 of int | C700 of int end
module M700_1 = struct type t = C700 of int | B700 | A700 end
let () = M700_0.(go [A700; B700 5; C700 5] (function A700 -> 0 | B700 n -> n + 1 | C700 n -> n + 2) [A700, A700; A700, B700 2; A700, C700 2; B700 1, A700; B700 1, B700 2; B700 1, C700 2; C700 1, A700; C700 1, B700 2; C700 1, C700 2])
let () = M700_1.(go [C700 5; B700; A700] (function C700 n -> n + 0 | B700 -> 1 | A700 -> 2) [C700 1, C700 2; C700 1, B700; C700 1, A700; B700, C700 2; B700, B700; B700, A700; A700, C700 2; A700, B700; A700, A700])
let () = print_newline ()

module M701_0 = struct type t = A701 | B701 of int | C701 of int end
module M701_1 = struct type t = C701 of int | B701 | A701 of int end
let () = M701_0.(go [A701; B701 5; C701 5] (function A701 -> 0 | B701 n -> n + 1 | C701 n -> n + 2) [A701, A701; A701, B701 2; A701, C701 2; B701 1, A701; B701 1, B701 2; B701 1, C701 2; C701 1, A701; C701 1, B701 2; C701 1, C701 2])
let () = M701_1.(go [C701 5; B701; A701 5] (function C701 n -> n + 0 | B701 -> 1 | A701 n -> n + 2) [C701 1, C701 2; C701 1, B701; C701 1, A701 2; B701, C701 2; B701, B701; B701, A701 2; A701 1, C701 2; A701 1, B701; A701 1, A701 2])
let () = print_newline ()

module M702_0 = struct type t = A702 | B702 of int | C702 of int end
module M702_1 = struct type t = C702 of int | B702 of int | A702 end
let () = M702_0.(go [A702; B702 5; C702 5] (function A702 -> 0 | B702 n -> n + 1 | C702 n -> n + 2) [A702, A702; A702, B702 2; A702, C702 2; B702 1, A702; B702 1, B702 2; C702 1, A702; C702 1, C702 2])
let () = M702_1.(go [C702 5; B702 5; A702] (function C702 n -> n + 0 | B702 n -> n + 1 | A702 -> 2) [C702 1, C702 2; C702 1, A702; B702 1, B702 2; B702 1, A702; A702, C702 2; A702, B702 2; A702, A702])
let () = print_newline ()

module M703_0 = struct type t = A703 | B703 of int | C703 of int end
module M703_1 = struct type t = C703 of int | B703 of int | A703 of int end
let () = M703_0.(go [A703; B703 5; C703 5] (function A703 -> 0 | B703 n -> n + 1 | C703 n -> n + 2) [A703, A703; A703, B703 2; A703, C703 2; B703 1, A703; B703 1, B703 2; C703 1, A703; C703 1, C703 2])
let () = M703_1.(go [C703 5; B703 5; A703 5] (function C703 n -> n + 0 | B703 n -> n + 1 | A703 n -> n + 2) [C703 1, C703 2; C703 1, A703 2; B703 1, B703 2; B703 1, A703 2; A703 1, C703 2; A703 1, B703 2; A703 1, A703 2])
let () = print_newline ()

module M704_0 = struct type t = A704 of int | B704 | C704 end
module M704_1 = struct type t = A704 end
let () = M704_0.(go [A704 5; B704; C704] (function A704 n -> n + 0 | B704 -> 1 | C704 -> 2) [A704 1, A704 2; A704 1, B704; A704 1, C704; B704, A704 2; B704, B704; B704, C704; C704, A704 2; C704, B704; C704, C704])
let () = M704_1.(go [A704] (function A704 -> 0) [A704, A704])
let () = print_newline ()

module M705_0 = struct type t = A705 of int | B705 | C705 end
module M705_1 = struct type t = A705 of int end
let () = M705_0.(go [A705 5; B705; C705] (function A705 n -> n + 0 | B705 -> 1 | C705 -> 2) [A705 1, A705 2; A705 1, B705; A705 1, C705; B705, A705 2; B705, B705; B705, C705; C705, A705 2; C705, B705; C705, C705])
let () = M705_1.(go [A705 5] (function A705 n -> n + 0) [A705 1, A705 2])
let () = print_newline ()

module M706_0 = struct type t = A706 of int | B706 | C706 end
module M706_1 = struct type t = B706 end
let () = M706_0.(go [A706 5; B706; C706] (function A706 n -> n + 0 | B706 -> 1 | C706 -> 2) [A706 1, A706 2; A706 1, B706; A706 1, C706; B706, A706 2; B706, B706; B706, C706; C706, A706 2; C706, B706; C706, C706])
let () = M706_1.(go [B706] (function B706 -> 0) [B706, B706])
let () = print_newline ()

module M707_0 = struct type t = A707 of int | B707 | C707 end
module M707_1 = struct type t = B707 of int end
let () = M707_0.(go [A707 5; B707; C707] (function A707 n -> n + 0 | B707 -> 1 | C707 -> 2) [A707 1, A707 2; A707 1, B707; A707 1, C707; B707, A707 2; B707, B707; B707, C707; C707, A707 2; C707, B707; C707, C707])
let () = M707_1.(go [B707 5] (function B707 n -> n + 0) [B707 1, B707 2])
let () = print_newline ()

module M708_0 = struct type t = A708 of int | B708 | C708 end
module M708_1 = struct type t = C708 end
let () = M708_0.(go [A708 5; B708; C708] (function A708 n -> n + 0 | B708 -> 1 | C708 -> 2) [A708 1, A708 2; A708 1, B708; A708 1, C708; B708, A708 2; B708, B708; B708, C708; C708, A708 2; C708, B708; C708, C708])
let () = M708_1.(go [C708] (function C708 -> 0) [C708, C708])
let () = print_newline ()

module M709_0 = struct type t = A709 of int | B709 | C709 end
module M709_1 = struct type t = C709 of int end
let () = M709_0.(go [A709 5; B709; C709] (function A709 n -> n + 0 | B709 -> 1 | C709 -> 2) [A709 1, A709 2; A709 1, B709; A709 1, C709; B709, A709 2; B709, B709; B709, C709; C709, A709 2; C709, B709; C709, C709])
let () = M709_1.(go [C709 5] (function C709 n -> n + 0) [C709 1, C709 2])
let () = print_newline ()

module M710_0 = struct type t = A710 of int | B710 | C710 end
module M710_1 = struct type t = A710 | B710 end
let () = M710_0.(go [A710 5; B710; C710] (function A710 n -> n + 0 | B710 -> 1 | C710 -> 2) [A710 1, A710 2; A710 1, B710; A710 1, C710; B710, A710 2; B710, B710; B710, C710; C710, A710 2; C710, B710; C710, C710])
let () = M710_1.(go [A710; B710] (function A710 -> 0 | B710 -> 1) [A710, A710; A710, B710; B710, A710; B710, B710])
let () = print_newline ()

module M711_0 = struct type t = A711 of int | B711 | C711 end
module M711_1 = struct type t = A711 | B711 of int end
let () = M711_0.(go [A711 5; B711; C711] (function A711 n -> n + 0 | B711 -> 1 | C711 -> 2) [A711 1, A711 2; A711 1, B711; A711 1, C711; B711, A711 2; B711, B711; B711, C711; C711, A711 2; C711, B711; C711, C711])
let () = M711_1.(go [A711; B711 5] (function A711 -> 0 | B711 n -> n + 1) [A711, A711; A711, B711 2; B711 1, A711; B711 1, B711 2])
let () = print_newline ()

module M712_0 = struct type t = A712 of int | B712 | C712 end
module M712_1 = struct type t = A712 of int | B712 end
let () = M712_0.(go [A712 5; B712; C712] (function A712 n -> n + 0 | B712 -> 1 | C712 -> 2) [A712 1, A712 2; A712 1, B712; A712 1, C712; B712, A712 2; B712, B712; B712, C712; C712, A712 2; C712, B712; C712, C712])
let () = M712_1.(go [A712 5; B712] (function A712 n -> n + 0 | B712 -> 1) [A712 1, A712 2; A712 1, B712; B712, A712 2; B712, B712])
let () = print_newline ()

module M713_0 = struct type t = A713 of int | B713 | C713 end
module M713_1 = struct type t = A713 of int | B713 of int end
let () = M713_0.(go [A713 5; B713; C713] (function A713 n -> n + 0 | B713 -> 1 | C713 -> 2) [A713 1, A713 2; A713 1, B713; A713 1, C713; B713, A713 2; B713, B713; B713, C713; C713, A713 2; C713, B713; C713, C713])
let () = M713_1.(go [A713 5; B713 5] (function A713 n -> n + 0 | B713 n -> n + 1) [A713 1, A713 2; A713 1, B713 2; B713 1, A713 2; B713 1, B713 2])
let () = print_newline ()

module M714_0 = struct type t = A714 of int | B714 | C714 end
module M714_1 = struct type t = A714 | C714 end
let () = M714_0.(go [A714 5; B714; C714] (function A714 n -> n + 0 | B714 -> 1 | C714 -> 2) [A714 1, A714 2; A714 1, B714; A714 1, C714; B714, A714 2; B714, B714; B714, C714; C714, A714 2; C714, B714; C714, C714])
let () = M714_1.(go [A714; C714] (function A714 -> 0 | C714 -> 1) [A714, A714; A714, C714; C714, A714; C714, C714])
let () = print_newline ()

module M715_0 = struct type t = A715 of int | B715 | C715 end
module M715_1 = struct type t = A715 | C715 of int end
let () = M715_0.(go [A715 5; B715; C715] (function A715 n -> n + 0 | B715 -> 1 | C715 -> 2) [A715 1, A715 2; A715 1, B715; A715 1, C715; B715, A715 2; B715, B715; B715, C715; C715, A715 2; C715, B715; C715, C715])
let () = M715_1.(go [A715; C715 5] (function A715 -> 0 | C715 n -> n + 1) [A715, A715; A715, C715 2; C715 1, A715; C715 1, C715 2])
let () = print_newline ()

module M716_0 = struct type t = A716 of int | B716 | C716 end
module M716_1 = struct type t = A716 of int | C716 end
let () = M716_0.(go [A716 5; B716; C716] (function A716 n -> n + 0 | B716 -> 1 | C716 -> 2) [A716 1, A716 2; A716 1, B716; A716 1, C716; B716, A716 2; B716, B716; B716, C716; C716, A716 2; C716, B716; C716, C716])
let () = M716_1.(go [A716 5; C716] (function A716 n -> n + 0 | C716 -> 1) [A716 1, A716 2; A716 1, C716; C716, A716 2; C716, C716])
let () = print_newline ()

module M717_0 = struct type t = A717 of int | B717 | C717 end
module M717_1 = struct type t = A717 of int | C717 of int end
let () = M717_0.(go [A717 5; B717; C717] (function A717 n -> n + 0 | B717 -> 1 | C717 -> 2) [A717 1, A717 2; A717 1, B717; A717 1, C717; B717, A717 2; B717, B717; B717, C717; C717, A717 2; C717, B717; C717, C717])
let () = M717_1.(go [A717 5; C717 5] (function A717 n -> n + 0 | C717 n -> n + 1) [A717 1, A717 2; A717 1, C717 2; C717 1, A717 2; C717 1, C717 2])
let () = print_newline ()

module M718_0 = struct type t = A718 of int | B718 | C718 end
module M718_1 = struct type t = B718 | A718 end
let () = M718_0.(go [A718 5; B718; C718] (function A718 n -> n + 0 | B718 -> 1 | C718 -> 2) [A718 1, A718 2; A718 1, B718; A718 1, C718; B718, A718 2; B718, B718; B718, C718; C718, A718 2; C718, B718; C718, C718])
let () = M718_1.(go [B718; A718] (function B718 -> 0 | A718 -> 1) [B718, B718; B718, A718; A718, B718; A718, A718])
let () = print_newline ()

module M719_0 = struct type t = A719 of int | B719 | C719 end
module M719_1 = struct type t = B719 | A719 of int end
let () = M719_0.(go [A719 5; B719; C719] (function A719 n -> n + 0 | B719 -> 1 | C719 -> 2) [A719 1, A719 2; A719 1, B719; A719 1, C719; B719, A719 2; B719, B719; B719, C719; C719, A719 2; C719, B719; C719, C719])
let () = M719_1.(go [B719; A719 5] (function B719 -> 0 | A719 n -> n + 1) [B719, B719; B719, A719 2; A719 1, B719; A719 1, A719 2])
let () = print_newline ()

module M720_0 = struct type t = A720 of int | B720 | C720 end
module M720_1 = struct type t = B720 of int | A720 end
let () = M720_0.(go [A720 5; B720; C720] (function A720 n -> n + 0 | B720 -> 1 | C720 -> 2) [A720 1, A720 2; A720 1, B720; A720 1, C720; B720, A720 2; B720, B720; B720, C720; C720, A720 2; C720, B720; C720, C720])
let () = M720_1.(go [B720 5; A720] (function B720 n -> n + 0 | A720 -> 1) [B720 1, B720 2; B720 1, A720; A720, B720 2; A720, A720])
let () = print_newline ()

module M721_0 = struct type t = A721 of int | B721 | C721 end
module M721_1 = struct type t = B721 of int | A721 of int end
let () = M721_0.(go [A721 5; B721; C721] (function A721 n -> n + 0 | B721 -> 1 | C721 -> 2) [A721 1, A721 2; A721 1, B721; A721 1, C721; B721, A721 2; B721, B721; B721, C721; C721, A721 2; C721, B721; C721, C721])
let () = M721_1.(go [B721 5; A721 5] (function B721 n -> n + 0 | A721 n -> n + 1) [B721 1, B721 2; B721 1, A721 2; A721 1, B721 2; A721 1, A721 2])
let () = print_newline ()

module M722_0 = struct type t = A722 of int | B722 | C722 end
module M722_1 = struct type t = B722 | C722 end
let () = M722_0.(go [A722 5; B722; C722] (function A722 n -> n + 0 | B722 -> 1 | C722 -> 2) [A722 1, A722 2; A722 1, B722; A722 1, C722; B722, A722 2; B722, B722; B722, C722; C722, A722 2; C722, B722; C722, C722])
let () = M722_1.(go [B722; C722] (function B722 -> 0 | C722 -> 1) [B722, B722; B722, C722; C722, B722; C722, C722])
let () = print_newline ()

module M723_0 = struct type t = A723 of int | B723 | C723 end
module M723_1 = struct type t = B723 | C723 of int end
let () = M723_0.(go [A723 5; B723; C723] (function A723 n -> n + 0 | B723 -> 1 | C723 -> 2) [A723 1, A723 2; A723 1, B723; A723 1, C723; B723, A723 2; B723, B723; B723, C723; C723, A723 2; C723, B723; C723, C723])
let () = M723_1.(go [B723; C723 5] (function B723 -> 0 | C723 n -> n + 1) [B723, B723; B723, C723 2; C723 1, B723; C723 1, C723 2])
let () = print_newline ()

module M724_0 = struct type t = A724 of int | B724 | C724 end
module M724_1 = struct type t = B724 of int | C724 end
let () = M724_0.(go [A724 5; B724; C724] (function A724 n -> n + 0 | B724 -> 1 | C724 -> 2) [A724 1, A724 2; A724 1, B724; A724 1, C724; B724, A724 2; B724, B724; B724, C724; C724, A724 2; C724, B724; C724, C724])
let () = M724_1.(go [B724 5; C724] (function B724 n -> n + 0 | C724 -> 1) [B724 1, B724 2; B724 1, C724; C724, B724 2; C724, C724])
let () = print_newline ()

module M725_0 = struct type t = A725 of int | B725 | C725 end
module M725_1 = struct type t = B725 of int | C725 of int end
let () = M725_0.(go [A725 5; B725; C725] (function A725 n -> n + 0 | B725 -> 1 | C725 -> 2) [A725 1, A725 2; A725 1, B725; A725 1, C725; B725, A725 2; B725, B725; B725, C725; C725, A725 2; C725, B725; C725, C725])
let () = M725_1.(go [B725 5; C725 5] (function B725 n -> n + 0 | C725 n -> n + 1) [B725 1, B725 2; B725 1, C725 2; C725 1, B725 2; C725 1, C725 2])
let () = print_newline ()

module M726_0 = struct type t = A726 of int | B726 | C726 end
module M726_1 = struct type t = C726 | A726 end
let () = M726_0.(go [A726 5; B726; C726] (function A726 n -> n + 0 | B726 -> 1 | C726 -> 2) [A726 1, A726 2; A726 1, B726; A726 1, C726; B726, A726 2; B726, B726; B726, C726; C726, A726 2; C726, B726; C726, C726])
let () = M726_1.(go [C726; A726] (function C726 -> 0 | A726 -> 1) [C726, C726; C726, A726; A726, C726; A726, A726])
let () = print_newline ()

module M727_0 = struct type t = A727 of int | B727 | C727 end
module M727_1 = struct type t = C727 | A727 of int end
let () = M727_0.(go [A727 5; B727; C727] (function A727 n -> n + 0 | B727 -> 1 | C727 -> 2) [A727 1, A727 2; A727 1, B727; A727 1, C727; B727, A727 2; B727, B727; B727, C727; C727, A727 2; C727, B727; C727, C727])
let () = M727_1.(go [C727; A727 5] (function C727 -> 0 | A727 n -> n + 1) [C727, C727; C727, A727 2; A727 1, C727; A727 1, A727 2])
let () = print_newline ()

module M728_0 = struct type t = A728 of int | B728 | C728 end
module M728_1 = struct type t = C728 of int | A728 end
let () = M728_0.(go [A728 5; B728; C728] (function A728 n -> n + 0 | B728 -> 1 | C728 -> 2) [A728 1, A728 2; A728 1, B728; A728 1, C728; B728, A728 2; B728, B728; B728, C728; C728, A728 2; C728, B728; C728, C728])
let () = M728_1.(go [C728 5; A728] (function C728 n -> n + 0 | A728 -> 1) [C728 1, C728 2; C728 1, A728; A728, C728 2; A728, A728])
let () = print_newline ()

module M729_0 = struct type t = A729 of int | B729 | C729 end
module M729_1 = struct type t = C729 of int | A729 of int end
let () = M729_0.(go [A729 5; B729; C729] (function A729 n -> n + 0 | B729 -> 1 | C729 -> 2) [A729 1, A729 2; A729 1, B729; A729 1, C729; B729, A729 2; B729, B729; B729, C729; C729, A729 2; C729, B729; C729, C729])
let () = M729_1.(go [C729 5; A729 5] (function C729 n -> n + 0 | A729 n -> n + 1) [C729 1, C729 2; C729 1, A729 2; A729 1, C729 2; A729 1, A729 2])
let () = print_newline ()

module M730_0 = struct type t = A730 of int | B730 | C730 end
module M730_1 = struct type t = C730 | B730 end
let () = M730_0.(go [A730 5; B730; C730] (function A730 n -> n + 0 | B730 -> 1 | C730 -> 2) [A730 1, A730 2; A730 1, B730; A730 1, C730; B730, A730 2; B730, B730; C730, A730 2; C730, C730])
let () = M730_1.(go [C730; B730] (function C730 -> 0 | B730 -> 1) [C730, C730; B730, B730])
let () = print_newline ()

module M731_0 = struct type t = A731 of int | B731 | C731 end
module M731_1 = struct type t = C731 | B731 of int end
let () = M731_0.(go [A731 5; B731; C731] (function A731 n -> n + 0 | B731 -> 1 | C731 -> 2) [A731 1, A731 2; A731 1, B731; A731 1, C731; B731, A731 2; B731, B731; B731, C731; C731, A731 2; C731, B731; C731, C731])
let () = M731_1.(go [C731; B731 5] (function C731 -> 0 | B731 n -> n + 1) [C731, C731; C731, B731 2; B731 1, C731; B731 1, B731 2])
let () = print_newline ()

module M732_0 = struct type t = A732 of int | B732 | C732 end
module M732_1 = struct type t = C732 of int | B732 end
let () = M732_0.(go [A732 5; B732; C732] (function A732 n -> n + 0 | B732 -> 1 | C732 -> 2) [A732 1, A732 2; A732 1, B732; A732 1, C732; B732, A732 2; B732, B732; B732, C732; C732, A732 2; C732, B732; C732, C732])
let () = M732_1.(go [C732 5; B732] (function C732 n -> n + 0 | B732 -> 1) [C732 1, C732 2; C732 1, B732; B732, C732 2; B732, B732])
let () = print_newline ()

module M733_0 = struct type t = A733 of int | B733 | C733 end
module M733_1 = struct type t = C733 of int | B733 of int end
let () = M733_0.(go [A733 5; B733; C733] (function A733 n -> n + 0 | B733 -> 1 | C733 -> 2) [A733 1, A733 2; A733 1, B733; A733 1, C733; B733, A733 2; B733, B733; B733, C733; C733, A733 2; C733, B733; C733, C733])
let () = M733_1.(go [C733 5; B733 5] (function C733 n -> n + 0 | B733 n -> n + 1) [C733 1, C733 2; C733 1, B733 2; B733 1, C733 2; B733 1, B733 2])
let () = print_newline ()

module M734_0 = struct type t = A734 of int | B734 | C734 end
module M734_1 = struct type t = A734 | B734 | C734 end
let () = M734_0.(go [A734 5; B734; C734] (function A734 n -> n + 0 | B734 -> 1 | C734 -> 2) [A734 1, A734 2; A734 1, B734; A734 1, C734; B734, A734 2; B734, B734; B734, C734; C734, A734 2; C734, B734; C734, C734])
let () = M734_1.(go [A734; B734; C734] (function A734 -> 0 | B734 -> 1 | C734 -> 2) [A734, A734; A734, B734; A734, C734; B734, A734; B734, B734; B734, C734; C734, A734; C734, B734; C734, C734])
let () = print_newline ()

module M735_0 = struct type t = A735 of int | B735 | C735 end
module M735_1 = struct type t = A735 | B735 | C735 of int end
let () = M735_0.(go [A735 5; B735; C735] (function A735 n -> n + 0 | B735 -> 1 | C735 -> 2) [A735 1, A735 2; A735 1, B735; A735 1, C735; B735, A735 2; B735, B735; B735, C735; C735, A735 2; C735, B735; C735, C735])
let () = M735_1.(go [A735; B735; C735 5] (function A735 -> 0 | B735 -> 1 | C735 n -> n + 2) [A735, A735; A735, B735; A735, C735 2; B735, A735; B735, B735; B735, C735 2; C735 1, A735; C735 1, B735; C735 1, C735 2])
let () = print_newline ()

module M736_0 = struct type t = A736 of int | B736 | C736 end
module M736_1 = struct type t = A736 | B736 of int | C736 end
let () = M736_0.(go [A736 5; B736; C736] (function A736 n -> n + 0 | B736 -> 1 | C736 -> 2) [A736 1, A736 2; A736 1, B736; A736 1, C736; B736, A736 2; B736, B736; B736, C736; C736, A736 2; C736, B736; C736, C736])
let () = M736_1.(go [A736; B736 5; C736] (function A736 -> 0 | B736 n -> n + 1 | C736 -> 2) [A736, A736; A736, B736 2; A736, C736; B736 1, A736; B736 1, B736 2; B736 1, C736; C736, A736; C736, B736 2; C736, C736])
let () = print_newline ()

module M737_0 = struct type t = A737 of int | B737 | C737 end
module M737_1 = struct type t = A737 | B737 of int | C737 of int end
let () = M737_0.(go [A737 5; B737; C737] (function A737 n -> n + 0 | B737 -> 1 | C737 -> 2) [A737 1, A737 2; A737 1, B737; A737 1, C737; B737, A737 2; B737, B737; B737, C737; C737, A737 2; C737, B737; C737, C737])
let () = M737_1.(go [A737; B737 5; C737 5] (function A737 -> 0 | B737 n -> n + 1 | C737 n -> n + 2) [A737, A737; A737, B737 2; A737, C737 2; B737 1, A737; B737 1, B737 2; B737 1, C737 2; C737 1, A737; C737 1, B737 2; C737 1, C737 2])
let () = print_newline ()

module M738_0 = struct type t = A738 of int | B738 | C738 end
module M738_1 = struct type t = A738 of int | B738 | C738 end
let () = M738_0.(go [A738 5; B738; C738] (function A738 n -> n + 0 | B738 -> 1 | C738 -> 2) [A738 1, A738 2; A738 1, B738; A738 1, C738; B738, A738 2; B738, B738; B738, C738; C738, A738 2; C738, B738; C738, C738])
let () = M738_1.(go [A738 5; B738; C738] (function A738 n -> n + 0 | B738 -> 1 | C738 -> 2) [A738 1, A738 2; A738 1, B738; A738 1, C738; B738, A738 2; B738, B738; B738, C738; C738, A738 2; C738, B738; C738, C738])
let () = print_newline ()

module M739_0 = struct type t = A739 of int | B739 | C739 end
module M739_1 = struct type t = A739 of int | B739 | C739 of int end
let () = M739_0.(go [A739 5; B739; C739] (function A739 n -> n + 0 | B739 -> 1 | C739 -> 2) [A739 1, A739 2; A739 1, B739; A739 1, C739; B739, A739 2; B739, B739; B739, C739; C739, A739 2; C739, B739; C739, C739])
let () = M739_1.(go [A739 5; B739; C739 5] (function A739 n -> n + 0 | B739 -> 1 | C739 n -> n + 2) [A739 1, A739 2; A739 1, B739; A739 1, C739 2; B739, A739 2; B739, B739; B739, C739 2; C739 1, A739 2; C739 1, B739; C739 1, C739 2])
let () = print_newline ()

module M740_0 = struct type t = A740 of int | B740 | C740 end
module M740_1 = struct type t = A740 of int | B740 of int | C740 end
let () = M740_0.(go [A740 5; B740; C740] (function A740 n -> n + 0 | B740 -> 1 | C740 -> 2) [A740 1, A740 2; A740 1, B740; A740 1, C740; B740, A740 2; B740, B740; B740, C740; C740, A740 2; C740, B740; C740, C740])
let () = M740_1.(go [A740 5; B740 5; C740] (function A740 n -> n + 0 | B740 n -> n + 1 | C740 -> 2) [A740 1, A740 2; A740 1, B740 2; A740 1, C740; B740 1, A740 2; B740 1, B740 2; B740 1, C740; C740, A740 2; C740, B740 2; C740, C740])
let () = print_newline ()

module M741_0 = struct type t = A741 of int | B741 | C741 end
module M741_1 = struct type t = A741 of int | B741 of int | C741 of int end
let () = M741_0.(go [A741 5; B741; C741] (function A741 n -> n + 0 | B741 -> 1 | C741 -> 2) [A741 1, A741 2; A741 1, B741; A741 1, C741; B741, A741 2; B741, B741; B741, C741; C741, A741 2; C741, B741; C741, C741])
let () = M741_1.(go [A741 5; B741 5; C741 5] (function A741 n -> n + 0 | B741 n -> n + 1 | C741 n -> n + 2) [A741 1, A741 2; A741 1, B741 2; A741 1, C741 2; B741 1, A741 2; B741 1, B741 2; B741 1, C741 2; C741 1, A741 2; C741 1, B741 2; C741 1, C741 2])
let () = print_newline ()

module M742_0 = struct type t = A742 of int | B742 | C742 end
module M742_1 = struct type t = A742 | C742 | B742 end
let () = M742_0.(go [A742 5; B742; C742] (function A742 n -> n + 0 | B742 -> 1 | C742 -> 2) [A742 1, A742 2; A742 1, B742; A742 1, C742; B742, A742 2; B742, B742; C742, A742 2; C742, C742])
let () = M742_1.(go [A742; C742; B742] (function A742 -> 0 | C742 -> 1 | B742 -> 2) [A742, A742; A742, C742; A742, B742; C742, A742; C742, C742; B742, A742; B742, B742])
let () = print_newline ()

module M743_0 = struct type t = A743 of int | B743 | C743 end
module M743_1 = struct type t = A743 | C743 | B743 of int end
let () = M743_0.(go [A743 5; B743; C743] (function A743 n -> n + 0 | B743 -> 1 | C743 -> 2) [A743 1, A743 2; A743 1, B743; A743 1, C743; B743, A743 2; B743, B743; B743, C743; C743, A743 2; C743, B743; C743, C743])
let () = M743_1.(go [A743; C743; B743 5] (function A743 -> 0 | C743 -> 1 | B743 n -> n + 2) [A743, A743; A743, C743; A743, B743 2; C743, A743; C743, C743; C743, B743 2; B743 1, A743; B743 1, C743; B743 1, B743 2])
let () = print_newline ()

module M744_0 = struct type t = A744 of int | B744 | C744 end
module M744_1 = struct type t = A744 | C744 of int | B744 end
let () = M744_0.(go [A744 5; B744; C744] (function A744 n -> n + 0 | B744 -> 1 | C744 -> 2) [A744 1, A744 2; A744 1, B744; A744 1, C744; B744, A744 2; B744, B744; B744, C744; C744, A744 2; C744, B744; C744, C744])
let () = M744_1.(go [A744; C744 5; B744] (function A744 -> 0 | C744 n -> n + 1 | B744 -> 2) [A744, A744; A744, C744 2; A744, B744; C744 1, A744; C744 1, C744 2; C744 1, B744; B744, A744; B744, C744 2; B744, B744])
let () = print_newline ()

module M745_0 = struct type t = A745 of int | B745 | C745 end
module M745_1 = struct type t = A745 | C745 of int | B745 of int end
let () = M745_0.(go [A745 5; B745; C745] (function A745 n -> n + 0 | B745 -> 1 | C745 -> 2) [A745 1, A745 2; A745 1, B745; A745 1, C745; B745, A745 2; B745, B745; B745, C745; C745, A745 2; C745, B745; C745, C745])
let () = M745_1.(go [A745; C745 5; B745 5] (function A745 -> 0 | C745 n -> n + 1 | B745 n -> n + 2) [A745, A745; A745, C745 2; A745, B745 2; C745 1, A745; C745 1, C745 2; C745 1, B745 2; B745 1, A745; B745 1, C745 2; B745 1, B745 2])
let () = print_newline ()

module M746_0 = struct type t = A746 of int | B746 | C746 end
module M746_1 = struct type t = A746 of int | C746 | B746 end
let () = M746_0.(go [A746 5; B746; C746] (function A746 n -> n + 0 | B746 -> 1 | C746 -> 2) [A746 1, A746 2; A746 1, B746; A746 1, C746; B746, A746 2; B746, B746; C746, A746 2; C746, C746])
let () = M746_1.(go [A746 5; C746; B746] (function A746 n -> n + 0 | C746 -> 1 | B746 -> 2) [A746 1, A746 2; A746 1, C746; A746 1, B746; C746, A746 2; C746, C746; B746, A746 2; B746, B746])
let () = print_newline ()

module M747_0 = struct type t = A747 of int | B747 | C747 end
module M747_1 = struct type t = A747 of int | C747 | B747 of int end
let () = M747_0.(go [A747 5; B747; C747] (function A747 n -> n + 0 | B747 -> 1 | C747 -> 2) [A747 1, A747 2; A747 1, B747; A747 1, C747; B747, A747 2; B747, B747; B747, C747; C747, A747 2; C747, B747; C747, C747])
let () = M747_1.(go [A747 5; C747; B747 5] (function A747 n -> n + 0 | C747 -> 1 | B747 n -> n + 2) [A747 1, A747 2; A747 1, C747; A747 1, B747 2; C747, A747 2; C747, C747; C747, B747 2; B747 1, A747 2; B747 1, C747; B747 1, B747 2])
let () = print_newline ()

module M748_0 = struct type t = A748 of int | B748 | C748 end
module M748_1 = struct type t = A748 of int | C748 of int | B748 end
let () = M748_0.(go [A748 5; B748; C748] (function A748 n -> n + 0 | B748 -> 1 | C748 -> 2) [A748 1, A748 2; A748 1, B748; A748 1, C748; B748, A748 2; B748, B748; B748, C748; C748, A748 2; C748, B748; C748, C748])
let () = M748_1.(go [A748 5; C748 5; B748] (function A748 n -> n + 0 | C748 n -> n + 1 | B748 -> 2) [A748 1, A748 2; A748 1, C748 2; A748 1, B748; C748 1, A748 2; C748 1, C748 2; C748 1, B748; B748, A748 2; B748, C748 2; B748, B748])
let () = print_newline ()

module M749_0 = struct type t = A749 of int | B749 | C749 end
module M749_1 = struct type t = A749 of int | C749 of int | B749 of int end
let () = M749_0.(go [A749 5; B749; C749] (function A749 n -> n + 0 | B749 -> 1 | C749 -> 2) [A749 1, A749 2; A749 1, B749; A749 1, C749; B749, A749 2; B749, B749; B749, C749; C749, A749 2; C749, B749; C749, C749])
let () = M749_1.(go [A749 5; C749 5; B749 5] (function A749 n -> n + 0 | C749 n -> n + 1 | B749 n -> n + 2) [A749 1, A749 2; A749 1, C749 2; A749 1, B749 2; C749 1, A749 2; C749 1, C749 2; C749 1, B749 2; B749 1, A749 2; B749 1, C749 2; B749 1, B749 2])
let () = print_newline ()

module M750_0 = struct type t = A750 of int | B750 | C750 end
module M750_1 = struct type t = B750 | A750 | C750 end
let () = M750_0.(go [A750 5; B750; C750] (function A750 n -> n + 0 | B750 -> 1 | C750 -> 2) [A750 1, A750 2; A750 1, B750; A750 1, C750; B750, A750 2; B750, B750; B750, C750; C750, A750 2; C750, B750; C750, C750])
let () = M750_1.(go [B750; A750; C750] (function B750 -> 0 | A750 -> 1 | C750 -> 2) [B750, B750; B750, A750; B750, C750; A750, B750; A750, A750; A750, C750; C750, B750; C750, A750; C750, C750])
let () = print_newline ()

module M751_0 = struct type t = A751 of int | B751 | C751 end
module M751_1 = struct type t = B751 | A751 | C751 of int end
let () = M751_0.(go [A751 5; B751; C751] (function A751 n -> n + 0 | B751 -> 1 | C751 -> 2) [A751 1, A751 2; A751 1, B751; A751 1, C751; B751, A751 2; B751, B751; B751, C751; C751, A751 2; C751, B751; C751, C751])
let () = M751_1.(go [B751; A751; C751 5] (function B751 -> 0 | A751 -> 1 | C751 n -> n + 2) [B751, B751; B751, A751; B751, C751 2; A751, B751; A751, A751; A751, C751 2; C751 1, B751; C751 1, A751; C751 1, C751 2])
let () = print_newline ()

module M752_0 = struct type t = A752 of int | B752 | C752 end
module M752_1 = struct type t = B752 | A752 of int | C752 end
let () = M752_0.(go [A752 5; B752; C752] (function A752 n -> n + 0 | B752 -> 1 | C752 -> 2) [A752 1, A752 2; A752 1, B752; A752 1, C752; B752, A752 2; B752, B752; B752, C752; C752, A752 2; C752, B752; C752, C752])
let () = M752_1.(go [B752; A752 5; C752] (function B752 -> 0 | A752 n -> n + 1 | C752 -> 2) [B752, B752; B752, A752 2; B752, C752; A752 1, B752; A752 1, A752 2; A752 1, C752; C752, B752; C752, A752 2; C752, C752])
let () = print_newline ()

module M753_0 = struct type t = A753 of int | B753 | C753 end
module M753_1 = struct type t = B753 | A753 of int | C753 of int end
let () = M753_0.(go [A753 5; B753; C753] (function A753 n -> n + 0 | B753 -> 1 | C753 -> 2) [A753 1, A753 2; A753 1, B753; A753 1, C753; B753, A753 2; B753, B753; B753, C753; C753, A753 2; C753, B753; C753, C753])
let () = M753_1.(go [B753; A753 5; C753 5] (function B753 -> 0 | A753 n -> n + 1 | C753 n -> n + 2) [B753, B753; B753, A753 2; B753, C753 2; A753 1, B753; A753 1, A753 2; A753 1, C753 2; C753 1, B753; C753 1, A753 2; C753 1, C753 2])
let () = print_newline ()

module M754_0 = struct type t = A754 of int | B754 | C754 end
module M754_1 = struct type t = B754 of int | A754 | C754 end
let () = M754_0.(go [A754 5; B754; C754] (function A754 n -> n + 0 | B754 -> 1 | C754 -> 2) [A754 1, A754 2; A754 1, B754; A754 1, C754; B754, A754 2; B754, B754; B754, C754; C754, A754 2; C754, B754; C754, C754])
let () = M754_1.(go [B754 5; A754; C754] (function B754 n -> n + 0 | A754 -> 1 | C754 -> 2) [B754 1, B754 2; B754 1, A754; B754 1, C754; A754, B754 2; A754, A754; A754, C754; C754, B754 2; C754, A754; C754, C754])
let () = print_newline ()

module M755_0 = struct type t = A755 of int | B755 | C755 end
module M755_1 = struct type t = B755 of int | A755 | C755 of int end
let () = M755_0.(go [A755 5; B755; C755] (function A755 n -> n + 0 | B755 -> 1 | C755 -> 2) [A755 1, A755 2; A755 1, B755; A755 1, C755; B755, A755 2; B755, B755; B755, C755; C755, A755 2; C755, B755; C755, C755])
let () = M755_1.(go [B755 5; A755; C755 5] (function B755 n -> n + 0 | A755 -> 1 | C755 n -> n + 2) [B755 1, B755 2; B755 1, A755; B755 1, C755 2; A755, B755 2; A755, A755; A755, C755 2; C755 1, B755 2; C755 1, A755; C755 1, C755 2])
let () = print_newline ()

module M756_0 = struct type t = A756 of int | B756 | C756 end
module M756_1 = struct type t = B756 of int | A756 of int | C756 end
let () = M756_0.(go [A756 5; B756; C756] (function A756 n -> n + 0 | B756 -> 1 | C756 -> 2) [A756 1, A756 2; A756 1, B756; A756 1, C756; B756, A756 2; B756, B756; B756, C756; C756, A756 2; C756, B756; C756, C756])
let () = M756_1.(go [B756 5; A756 5; C756] (function B756 n -> n + 0 | A756 n -> n + 1 | C756 -> 2) [B756 1, B756 2; B756 1, A756 2; B756 1, C756; A756 1, B756 2; A756 1, A756 2; A756 1, C756; C756, B756 2; C756, A756 2; C756, C756])
let () = print_newline ()

module M757_0 = struct type t = A757 of int | B757 | C757 end
module M757_1 = struct type t = B757 of int | A757 of int | C757 of int end
let () = M757_0.(go [A757 5; B757; C757] (function A757 n -> n + 0 | B757 -> 1 | C757 -> 2) [A757 1, A757 2; A757 1, B757; A757 1, C757; B757, A757 2; B757, B757; B757, C757; C757, A757 2; C757, B757; C757, C757])
let () = M757_1.(go [B757 5; A757 5; C757 5] (function B757 n -> n + 0 | A757 n -> n + 1 | C757 n -> n + 2) [B757 1, B757 2; B757 1, A757 2; B757 1, C757 2; A757 1, B757 2; A757 1, A757 2; A757 1, C757 2; C757 1, B757 2; C757 1, A757 2; C757 1, C757 2])
let () = print_newline ()

module M758_0 = struct type t = A758 of int | B758 | C758 end
module M758_1 = struct type t = B758 | C758 | A758 end
let () = M758_0.(go [A758 5; B758; C758] (function A758 n -> n + 0 | B758 -> 1 | C758 -> 2) [A758 1, A758 2; A758 1, B758; A758 1, C758; B758, A758 2; B758, B758; B758, C758; C758, A758 2; C758, B758; C758, C758])
let () = M758_1.(go [B758; C758; A758] (function B758 -> 0 | C758 -> 1 | A758 -> 2) [B758, B758; B758, C758; B758, A758; C758, B758; C758, C758; C758, A758; A758, B758; A758, C758; A758, A758])
let () = print_newline ()

module M759_0 = struct type t = A759 of int | B759 | C759 end
module M759_1 = struct type t = B759 | C759 | A759 of int end
let () = M759_0.(go [A759 5; B759; C759] (function A759 n -> n + 0 | B759 -> 1 | C759 -> 2) [A759 1, A759 2; A759 1, B759; A759 1, C759; B759, A759 2; B759, B759; B759, C759; C759, A759 2; C759, B759; C759, C759])
let () = M759_1.(go [B759; C759; A759 5] (function B759 -> 0 | C759 -> 1 | A759 n -> n + 2) [B759, B759; B759, C759; B759, A759 2; C759, B759; C759, C759; C759, A759 2; A759 1, B759; A759 1, C759; A759 1, A759 2])
let () = print_newline ()

module M760_0 = struct type t = A760 of int | B760 | C760 end
module M760_1 = struct type t = B760 | C760 of int | A760 end
let () = M760_0.(go [A760 5; B760; C760] (function A760 n -> n + 0 | B760 -> 1 | C760 -> 2) [A760 1, A760 2; A760 1, B760; A760 1, C760; B760, A760 2; B760, B760; B760, C760; C760, A760 2; C760, B760; C760, C760])
let () = M760_1.(go [B760; C760 5; A760] (function B760 -> 0 | C760 n -> n + 1 | A760 -> 2) [B760, B760; B760, C760 2; B760, A760; C760 1, B760; C760 1, C760 2; C760 1, A760; A760, B760; A760, C760 2; A760, A760])
let () = print_newline ()

module M761_0 = struct type t = A761 of int | B761 | C761 end
module M761_1 = struct type t = B761 | C761 of int | A761 of int end
let () = M761_0.(go [A761 5; B761; C761] (function A761 n -> n + 0 | B761 -> 1 | C761 -> 2) [A761 1, A761 2; A761 1, B761; A761 1, C761; B761, A761 2; B761, B761; B761, C761; C761, A761 2; C761, B761; C761, C761])
let () = M761_1.(go [B761; C761 5; A761 5] (function B761 -> 0 | C761 n -> n + 1 | A761 n -> n + 2) [B761, B761; B761, C761 2; B761, A761 2; C761 1, B761; C761 1, C761 2; C761 1, A761 2; A761 1, B761; A761 1, C761 2; A761 1, A761 2])
let () = print_newline ()

module M762_0 = struct type t = A762 of int | B762 | C762 end
module M762_1 = struct type t = B762 of int | C762 | A762 end
let () = M762_0.(go [A762 5; B762; C762] (function A762 n -> n + 0 | B762 -> 1 | C762 -> 2) [A762 1, A762 2; A762 1, B762; A762 1, C762; B762, A762 2; B762, B762; B762, C762; C762, A762 2; C762, B762; C762, C762])
let () = M762_1.(go [B762 5; C762; A762] (function B762 n -> n + 0 | C762 -> 1 | A762 -> 2) [B762 1, B762 2; B762 1, C762; B762 1, A762; C762, B762 2; C762, C762; C762, A762; A762, B762 2; A762, C762; A762, A762])
let () = print_newline ()

module M763_0 = struct type t = A763 of int | B763 | C763 end
module M763_1 = struct type t = B763 of int | C763 | A763 of int end
let () = M763_0.(go [A763 5; B763; C763] (function A763 n -> n + 0 | B763 -> 1 | C763 -> 2) [A763 1, A763 2; A763 1, B763; A763 1, C763; B763, A763 2; B763, B763; B763, C763; C763, A763 2; C763, B763; C763, C763])
let () = M763_1.(go [B763 5; C763; A763 5] (function B763 n -> n + 0 | C763 -> 1 | A763 n -> n + 2) [B763 1, B763 2; B763 1, C763; B763 1, A763 2; C763, B763 2; C763, C763; C763, A763 2; A763 1, B763 2; A763 1, C763; A763 1, A763 2])
let () = print_newline ()

module M764_0 = struct type t = A764 of int | B764 | C764 end
module M764_1 = struct type t = B764 of int | C764 of int | A764 end
let () = M764_0.(go [A764 5; B764; C764] (function A764 n -> n + 0 | B764 -> 1 | C764 -> 2) [A764 1, A764 2; A764 1, B764; A764 1, C764; B764, A764 2; B764, B764; B764, C764; C764, A764 2; C764, B764; C764, C764])
let () = M764_1.(go [B764 5; C764 5; A764] (function B764 n -> n + 0 | C764 n -> n + 1 | A764 -> 2) [B764 1, B764 2; B764 1, C764 2; B764 1, A764; C764 1, B764 2; C764 1, C764 2; C764 1, A764; A764, B764 2; A764, C764 2; A764, A764])
let () = print_newline ()

module M765_0 = struct type t = A765 of int | B765 | C765 end
module M765_1 = struct type t = B765 of int | C765 of int | A765 of int end
let () = M765_0.(go [A765 5; B765; C765] (function A765 n -> n + 0 | B765 -> 1 | C765 -> 2) [A765 1, A765 2; A765 1, B765; A765 1, C765; B765, A765 2; B765, B765; B765, C765; C765, A765 2; C765, B765; C765, C765])
let () = M765_1.(go [B765 5; C765 5; A765 5] (function B765 n -> n + 0 | C765 n -> n + 1 | A765 n -> n + 2) [B765 1, B765 2; B765 1, C765 2; B765 1, A765 2; C765 1, B765 2; C765 1, C765 2; C765 1, A765 2; A765 1, B765 2; A765 1, C765 2; A765 1, A765 2])
let () = print_newline ()

module M766_0 = struct type t = A766 of int | B766 | C766 end
module M766_1 = struct type t = C766 | A766 | B766 end
let () = M766_0.(go [A766 5; B766; C766] (function A766 n -> n + 0 | B766 -> 1 | C766 -> 2) [A766 1, A766 2; A766 1, B766; A766 1, C766; B766, A766 2; B766, B766; C766, A766 2; C766, C766])
let () = M766_1.(go [C766; A766; B766] (function C766 -> 0 | A766 -> 1 | B766 -> 2) [C766, C766; C766, A766; A766, C766; A766, A766; A766, B766; B766, A766; B766, B766])
let () = print_newline ()

module M767_0 = struct type t = A767 of int | B767 | C767 end
module M767_1 = struct type t = C767 | A767 | B767 of int end
let () = M767_0.(go [A767 5; B767; C767] (function A767 n -> n + 0 | B767 -> 1 | C767 -> 2) [A767 1, A767 2; A767 1, B767; A767 1, C767; B767, A767 2; B767, B767; B767, C767; C767, A767 2; C767, B767; C767, C767])
let () = M767_1.(go [C767; A767; B767 5] (function C767 -> 0 | A767 -> 1 | B767 n -> n + 2) [C767, C767; C767, A767; C767, B767 2; A767, C767; A767, A767; A767, B767 2; B767 1, C767; B767 1, A767; B767 1, B767 2])
let () = print_newline ()

module M768_0 = struct type t = A768 of int | B768 | C768 end
module M768_1 = struct type t = C768 | A768 of int | B768 end
let () = M768_0.(go [A768 5; B768; C768] (function A768 n -> n + 0 | B768 -> 1 | C768 -> 2) [A768 1, A768 2; A768 1, B768; A768 1, C768; B768, A768 2; B768, B768; C768, A768 2; C768, C768])
let () = M768_1.(go [C768; A768 5; B768] (function C768 -> 0 | A768 n -> n + 1 | B768 -> 2) [C768, C768; C768, A768 2; A768 1, C768; A768 1, A768 2; A768 1, B768; B768, A768 2; B768, B768])
let () = print_newline ()

module M769_0 = struct type t = A769 of int | B769 | C769 end
module M769_1 = struct type t = C769 | A769 of int | B769 of int end
let () = M769_0.(go [A769 5; B769; C769] (function A769 n -> n + 0 | B769 -> 1 | C769 -> 2) [A769 1, A769 2; A769 1, B769; A769 1, C769; B769, A769 2; B769, B769; B769, C769; C769, A769 2; C769, B769; C769, C769])
let () = M769_1.(go [C769; A769 5; B769 5] (function C769 -> 0 | A769 n -> n + 1 | B769 n -> n + 2) [C769, C769; C769, A769 2; C769, B769 2; A769 1, C769; A769 1, A769 2; A769 1, B769 2; B769 1, C769; B769 1, A769 2; B769 1, B769 2])
let () = print_newline ()

module M770_0 = struct type t = A770 of int | B770 | C770 end
module M770_1 = struct type t = C770 of int | A770 | B770 end
let () = M770_0.(go [A770 5; B770; C770] (function A770 n -> n + 0 | B770 -> 1 | C770 -> 2) [A770 1, A770 2; A770 1, B770; A770 1, C770; B770, A770 2; B770, B770; B770, C770; C770, A770 2; C770, B770; C770, C770])
let () = M770_1.(go [C770 5; A770; B770] (function C770 n -> n + 0 | A770 -> 1 | B770 -> 2) [C770 1, C770 2; C770 1, A770; C770 1, B770; A770, C770 2; A770, A770; A770, B770; B770, C770 2; B770, A770; B770, B770])
let () = print_newline ()

module M771_0 = struct type t = A771 of int | B771 | C771 end
module M771_1 = struct type t = C771 of int | A771 | B771 of int end
let () = M771_0.(go [A771 5; B771; C771] (function A771 n -> n + 0 | B771 -> 1 | C771 -> 2) [A771 1, A771 2; A771 1, B771; A771 1, C771; B771, A771 2; B771, B771; B771, C771; C771, A771 2; C771, B771; C771, C771])
let () = M771_1.(go [C771 5; A771; B771 5] (function C771 n -> n + 0 | A771 -> 1 | B771 n -> n + 2) [C771 1, C771 2; C771 1, A771; C771 1, B771 2; A771, C771 2; A771, A771; A771, B771 2; B771 1, C771 2; B771 1, A771; B771 1, B771 2])
let () = print_newline ()

module M772_0 = struct type t = A772 of int | B772 | C772 end
module M772_1 = struct type t = C772 of int | A772 of int | B772 end
let () = M772_0.(go [A772 5; B772; C772] (function A772 n -> n + 0 | B772 -> 1 | C772 -> 2) [A772 1, A772 2; A772 1, B772; A772 1, C772; B772, A772 2; B772, B772; B772, C772; C772, A772 2; C772, B772; C772, C772])
let () = M772_1.(go [C772 5; A772 5; B772] (function C772 n -> n + 0 | A772 n -> n + 1 | B772 -> 2) [C772 1, C772 2; C772 1, A772 2; C772 1, B772; A772 1, C772 2; A772 1, A772 2; A772 1, B772; B772, C772 2; B772, A772 2; B772, B772])
let () = print_newline ()

module M773_0 = struct type t = A773 of int | B773 | C773 end
module M773_1 = struct type t = C773 of int | A773 of int | B773 of int end
let () = M773_0.(go [A773 5; B773; C773] (function A773 n -> n + 0 | B773 -> 1 | C773 -> 2) [A773 1, A773 2; A773 1, B773; A773 1, C773; B773, A773 2; B773, B773; B773, C773; C773, A773 2; C773, B773; C773, C773])
let () = M773_1.(go [C773 5; A773 5; B773 5] (function C773 n -> n + 0 | A773 n -> n + 1 | B773 n -> n + 2) [C773 1, C773 2; C773 1, A773 2; C773 1, B773 2; A773 1, C773 2; A773 1, A773 2; A773 1, B773 2; B773 1, C773 2; B773 1, A773 2; B773 1, B773 2])
let () = print_newline ()

module M774_0 = struct type t = A774 of int | B774 | C774 end
module M774_1 = struct type t = C774 | B774 | A774 end
let () = M774_0.(go [A774 5; B774; C774] (function A774 n -> n + 0 | B774 -> 1 | C774 -> 2) [A774 1, A774 2; A774 1, B774; A774 1, C774; B774, A774 2; B774, B774; C774, A774 2; C774, C774])
let () = M774_1.(go [C774; B774; A774] (function C774 -> 0 | B774 -> 1 | A774 -> 2) [C774, C774; C774, A774; B774, B774; B774, A774; A774, C774; A774, B774; A774, A774])
let () = print_newline ()

module M775_0 = struct type t = A775 of int | B775 | C775 end
module M775_1 = struct type t = C775 | B775 | A775 of int end
let () = M775_0.(go [A775 5; B775; C775] (function A775 n -> n + 0 | B775 -> 1 | C775 -> 2) [A775 1, A775 2; A775 1, B775; A775 1, C775; B775, A775 2; B775, B775; C775, A775 2; C775, C775])
let () = M775_1.(go [C775; B775; A775 5] (function C775 -> 0 | B775 -> 1 | A775 n -> n + 2) [C775, C775; C775, A775 2; B775, B775; B775, A775 2; A775 1, C775; A775 1, B775; A775 1, A775 2])
let () = print_newline ()

module M776_0 = struct type t = A776 of int | B776 | C776 end
module M776_1 = struct type t = C776 | B776 of int | A776 end
let () = M776_0.(go [A776 5; B776; C776] (function A776 n -> n + 0 | B776 -> 1 | C776 -> 2) [A776 1, A776 2; A776 1, B776; A776 1, C776; B776, A776 2; B776, B776; B776, C776; C776, A776 2; C776, B776; C776, C776])
let () = M776_1.(go [C776; B776 5; A776] (function C776 -> 0 | B776 n -> n + 1 | A776 -> 2) [C776, C776; C776, B776 2; C776, A776; B776 1, C776; B776 1, B776 2; B776 1, A776; A776, C776; A776, B776 2; A776, A776])
let () = print_newline ()

module M777_0 = struct type t = A777 of int | B777 | C777 end
module M777_1 = struct type t = C777 | B777 of int | A777 of int end
let () = M777_0.(go [A777 5; B777; C777] (function A777 n -> n + 0 | B777 -> 1 | C777 -> 2) [A777 1, A777 2; A777 1, B777; A777 1, C777; B777, A777 2; B777, B777; B777, C777; C777, A777 2; C777, B777; C777, C777])
let () = M777_1.(go [C777; B777 5; A777 5] (function C777 -> 0 | B777 n -> n + 1 | A777 n -> n + 2) [C777, C777; C777, B777 2; C777, A777 2; B777 1, C777; B777 1, B777 2; B777 1, A777 2; A777 1, C777; A777 1, B777 2; A777 1, A777 2])
let () = print_newline ()

module M778_0 = struct type t = A778 of int | B778 | C778 end
module M778_1 = struct type t = C778 of int | B778 | A778 end
let () = M778_0.(go [A778 5; B778; C778] (function A778 n -> n + 0 | B778 -> 1 | C778 -> 2) [A778 1, A778 2; A778 1, B778; A778 1, C778; B778, A778 2; B778, B778; B778, C778; C778, A778 2; C778, B778; C778, C778])
let () = M778_1.(go [C778 5; B778; A778] (function C778 n -> n + 0 | B778 -> 1 | A778 -> 2) [C778 1, C778 2; C778 1, B778; C778 1, A778; B778, C778 2; B778, B778; B778, A778; A778, C778 2; A778, B778; A778, A778])
let () = print_newline ()

module M779_0 = struct type t = A779 of int | B779 | C779 end
module M779_1 = struct type t = C779 of int | B779 | A779 of int end
let () = M779_0.(go [A779 5; B779; C779] (function A779 n -> n + 0 | B779 -> 1 | C779 -> 2) [A779 1, A779 2; A779 1, B779; A779 1, C779; B779, A779 2; B779, B779; B779, C779; C779, A779 2; C779, B779; C779, C779])
let () = M779_1.(go [C779 5; B779; A779 5] (function C779 n -> n + 0 | B779 -> 1 | A779 n -> n + 2) [C779 1, C779 2; C779 1, B779; C779 1, A779 2; B779, C779 2; B779, B779; B779, A779 2; A779 1, C779 2; A779 1, B779; A779 1, A779 2])
let () = print_newline ()

module M780_0 = struct type t = A780 of int | B780 | C780 end
module M780_1 = struct type t = C780 of int | B780 of int | A780 end
let () = M780_0.(go [A780 5; B780; C780] (function A780 n -> n + 0 | B780 -> 1 | C780 -> 2) [A780 1, A780 2; A780 1, B780; A780 1, C780; B780, A780 2; B780, B780; B780, C780; C780, A780 2; C780, B780; C780, C780])
let () = M780_1.(go [C780 5; B780 5; A780] (function C780 n -> n + 0 | B780 n -> n + 1 | A780 -> 2) [C780 1, C780 2; C780 1, B780 2; C780 1, A780; B780 1, C780 2; B780 1, B780 2; B780 1, A780; A780, C780 2; A780, B780 2; A780, A780])
let () = print_newline ()

module M781_0 = struct type t = A781 of int | B781 | C781 end
module M781_1 = struct type t = C781 of int | B781 of int | A781 of int end
let () = M781_0.(go [A781 5; B781; C781] (function A781 n -> n + 0 | B781 -> 1 | C781 -> 2) [A781 1, A781 2; A781 1, B781; A781 1, C781; B781, A781 2; B781, B781; B781, C781; C781, A781 2; C781, B781; C781, C781])
let () = M781_1.(go [C781 5; B781 5; A781 5] (function C781 n -> n + 0 | B781 n -> n + 1 | A781 n -> n + 2) [C781 1, C781 2; C781 1, B781 2; C781 1, A781 2; B781 1, C781 2; B781 1, B781 2; B781 1, A781 2; A781 1, C781 2; A781 1, B781 2; A781 1, A781 2])
let () = print_newline ()

module M782_0 = struct type t = A782 of int | B782 | C782 of int end
module M782_1 = struct type t = A782 end
let () = M782_0.(go [A782 5; B782; C782 5] (function A782 n -> n + 0 | B782 -> 1 | C782 n -> n + 2) [A782 1, A782 2; A782 1, B782; A782 1, C782 2; B782, A782 2; B782, B782; B782, C782 2; C782 1, A782 2; C782 1, B782; C782 1, C782 2])
let () = M782_1.(go [A782] (function A782 -> 0) [A782, A782])
let () = print_newline ()

module M783_0 = struct type t = A783 of int | B783 | C783 of int end
module M783_1 = struct type t = A783 of int end
let () = M783_0.(go [A783 5; B783; C783 5] (function A783 n -> n + 0 | B783 -> 1 | C783 n -> n + 2) [A783 1, A783 2; A783 1, B783; A783 1, C783 2; B783, A783 2; B783, B783; B783, C783 2; C783 1, A783 2; C783 1, B783; C783 1, C783 2])
let () = M783_1.(go [A783 5] (function A783 n -> n + 0) [A783 1, A783 2])
let () = print_newline ()

module M784_0 = struct type t = A784 of int | B784 | C784 of int end
module M784_1 = struct type t = B784 end
let () = M784_0.(go [A784 5; B784; C784 5] (function A784 n -> n + 0 | B784 -> 1 | C784 n -> n + 2) [A784 1, A784 2; A784 1, B784; A784 1, C784 2; B784, A784 2; B784, B784; B784, C784 2; C784 1, A784 2; C784 1, B784; C784 1, C784 2])
let () = M784_1.(go [B784] (function B784 -> 0) [B784, B784])
let () = print_newline ()

module M785_0 = struct type t = A785 of int | B785 | C785 of int end
module M785_1 = struct type t = B785 of int end
let () = M785_0.(go [A785 5; B785; C785 5] (function A785 n -> n + 0 | B785 -> 1 | C785 n -> n + 2) [A785 1, A785 2; A785 1, B785; A785 1, C785 2; B785, A785 2; B785, B785; B785, C785 2; C785 1, A785 2; C785 1, B785; C785 1, C785 2])
let () = M785_1.(go [B785 5] (function B785 n -> n + 0) [B785 1, B785 2])
let () = print_newline ()

module M786_0 = struct type t = A786 of int | B786 | C786 of int end
module M786_1 = struct type t = C786 end
let () = M786_0.(go [A786 5; B786; C786 5] (function A786 n -> n + 0 | B786 -> 1 | C786 n -> n + 2) [A786 1, A786 2; A786 1, B786; A786 1, C786 2; B786, A786 2; B786, B786; B786, C786 2; C786 1, A786 2; C786 1, B786; C786 1, C786 2])
let () = M786_1.(go [C786] (function C786 -> 0) [C786, C786])
let () = print_newline ()

module M787_0 = struct type t = A787 of int | B787 | C787 of int end
module M787_1 = struct type t = C787 of int end
let () = M787_0.(go [A787 5; B787; C787 5] (function A787 n -> n + 0 | B787 -> 1 | C787 n -> n + 2) [A787 1, A787 2; A787 1, B787; A787 1, C787 2; B787, A787 2; B787, B787; B787, C787 2; C787 1, A787 2; C787 1, B787; C787 1, C787 2])
let () = M787_1.(go [C787 5] (function C787 n -> n + 0) [C787 1, C787 2])
let () = print_newline ()

module M788_0 = struct type t = A788 of int | B788 | C788 of int end
module M788_1 = struct type t = A788 | B788 end
let () = M788_0.(go [A788 5; B788; C788 5] (function A788 n -> n + 0 | B788 -> 1 | C788 n -> n + 2) [A788 1, A788 2; A788 1, B788; A788 1, C788 2; B788, A788 2; B788, B788; B788, C788 2; C788 1, A788 2; C788 1, B788; C788 1, C788 2])
let () = M788_1.(go [A788; B788] (function A788 -> 0 | B788 -> 1) [A788, A788; A788, B788; B788, A788; B788, B788])
let () = print_newline ()

module M789_0 = struct type t = A789 of int | B789 | C789 of int end
module M789_1 = struct type t = A789 | B789 of int end
let () = M789_0.(go [A789 5; B789; C789 5] (function A789 n -> n + 0 | B789 -> 1 | C789 n -> n + 2) [A789 1, A789 2; A789 1, B789; A789 1, C789 2; B789, A789 2; B789, B789; B789, C789 2; C789 1, A789 2; C789 1, B789; C789 1, C789 2])
let () = M789_1.(go [A789; B789 5] (function A789 -> 0 | B789 n -> n + 1) [A789, A789; A789, B789 2; B789 1, A789; B789 1, B789 2])
let () = print_newline ()

module M790_0 = struct type t = A790 of int | B790 | C790 of int end
module M790_1 = struct type t = A790 of int | B790 end
let () = M790_0.(go [A790 5; B790; C790 5] (function A790 n -> n + 0 | B790 -> 1 | C790 n -> n + 2) [A790 1, A790 2; A790 1, B790; A790 1, C790 2; B790, A790 2; B790, B790; B790, C790 2; C790 1, A790 2; C790 1, B790; C790 1, C790 2])
let () = M790_1.(go [A790 5; B790] (function A790 n -> n + 0 | B790 -> 1) [A790 1, A790 2; A790 1, B790; B790, A790 2; B790, B790])
let () = print_newline ()

module M791_0 = struct type t = A791 of int | B791 | C791 of int end
module M791_1 = struct type t = A791 of int | B791 of int end
let () = M791_0.(go [A791 5; B791; C791 5] (function A791 n -> n + 0 | B791 -> 1 | C791 n -> n + 2) [A791 1, A791 2; A791 1, B791; A791 1, C791 2; B791, A791 2; B791, B791; B791, C791 2; C791 1, A791 2; C791 1, B791; C791 1, C791 2])
let () = M791_1.(go [A791 5; B791 5] (function A791 n -> n + 0 | B791 n -> n + 1) [A791 1, A791 2; A791 1, B791 2; B791 1, A791 2; B791 1, B791 2])
let () = print_newline ()

module M792_0 = struct type t = A792 of int | B792 | C792 of int end
module M792_1 = struct type t = A792 | C792 end
let () = M792_0.(go [A792 5; B792; C792 5] (function A792 n -> n + 0 | B792 -> 1 | C792 n -> n + 2) [A792 1, A792 2; A792 1, B792; A792 1, C792 2; B792, A792 2; B792, B792; B792, C792 2; C792 1, A792 2; C792 1, B792; C792 1, C792 2])
let () = M792_1.(go [A792; C792] (function A792 -> 0 | C792 -> 1) [A792, A792; A792, C792; C792, A792; C792, C792])
let () = print_newline ()

module M793_0 = struct type t = A793 of int | B793 | C793 of int end
module M793_1 = struct type t = A793 | C793 of int end
let () = M793_0.(go [A793 5; B793; C793 5] (function A793 n -> n + 0 | B793 -> 1 | C793 n -> n + 2) [A793 1, A793 2; A793 1, B793; A793 1, C793 2; B793, A793 2; B793, B793; B793, C793 2; C793 1, A793 2; C793 1, B793; C793 1, C793 2])
let () = M793_1.(go [A793; C793 5] (function A793 -> 0 | C793 n -> n + 1) [A793, A793; A793, C793 2; C793 1, A793; C793 1, C793 2])
let () = print_newline ()

module M794_0 = struct type t = A794 of int | B794 | C794 of int end
module M794_1 = struct type t = A794 of int | C794 end
let () = M794_0.(go [A794 5; B794; C794 5] (function A794 n -> n + 0 | B794 -> 1 | C794 n -> n + 2) [A794 1, A794 2; A794 1, B794; A794 1, C794 2; B794, A794 2; B794, B794; B794, C794 2; C794 1, A794 2; C794 1, B794; C794 1, C794 2])
let () = M794_1.(go [A794 5; C794] (function A794 n -> n + 0 | C794 -> 1) [A794 1, A794 2; A794 1, C794; C794, A794 2; C794, C794])
let () = print_newline ()

module M795_0 = struct type t = A795 of int | B795 | C795 of int end
module M795_1 = struct type t = A795 of int | C795 of int end
let () = M795_0.(go [A795 5; B795; C795 5] (function A795 n -> n + 0 | B795 -> 1 | C795 n -> n + 2) [A795 1, A795 2; A795 1, B795; A795 1, C795 2; B795, A795 2; B795, B795; B795, C795 2; C795 1, A795 2; C795 1, B795; C795 1, C795 2])
let () = M795_1.(go [A795 5; C795 5] (function A795 n -> n + 0 | C795 n -> n + 1) [A795 1, A795 2; A795 1, C795 2; C795 1, A795 2; C795 1, C795 2])
let () = print_newline ()

module M796_0 = struct type t = A796 of int | B796 | C796 of int end
module M796_1 = struct type t = B796 | A796 end
let () = M796_0.(go [A796 5; B796; C796 5] (function A796 n -> n + 0 | B796 -> 1 | C796 n -> n + 2) [A796 1, A796 2; A796 1, B796; A796 1, C796 2; B796, A796 2; B796, B796; B796, C796 2; C796 1, A796 2; C796 1, B796; C796 1, C796 2])
let () = M796_1.(go [B796; A796] (function B796 -> 0 | A796 -> 1) [B796, B796; B796, A796; A796, B796; A796, A796])
let () = print_newline ()

module M797_0 = struct type t = A797 of int | B797 | C797 of int end
module M797_1 = struct type t = B797 | A797 of int end
let () = M797_0.(go [A797 5; B797; C797 5] (function A797 n -> n + 0 | B797 -> 1 | C797 n -> n + 2) [A797 1, A797 2; A797 1, B797; A797 1, C797 2; B797, A797 2; B797, B797; B797, C797 2; C797 1, A797 2; C797 1, B797; C797 1, C797 2])
let () = M797_1.(go [B797; A797 5] (function B797 -> 0 | A797 n -> n + 1) [B797, B797; B797, A797 2; A797 1, B797; A797 1, A797 2])
let () = print_newline ()

module M798_0 = struct type t = A798 of int | B798 | C798 of int end
module M798_1 = struct type t = B798 of int | A798 end
let () = M798_0.(go [A798 5; B798; C798 5] (function A798 n -> n + 0 | B798 -> 1 | C798 n -> n + 2) [A798 1, A798 2; A798 1, B798; A798 1, C798 2; B798, A798 2; B798, B798; B798, C798 2; C798 1, A798 2; C798 1, B798; C798 1, C798 2])
let () = M798_1.(go [B798 5; A798] (function B798 n -> n + 0 | A798 -> 1) [B798 1, B798 2; B798 1, A798; A798, B798 2; A798, A798])
let () = print_newline ()

module M799_0 = struct type t = A799 of int | B799 | C799 of int end
module M799_1 = struct type t = B799 of int | A799 of int end
let () = M799_0.(go [A799 5; B799; C799 5] (function A799 n -> n + 0 | B799 -> 1 | C799 n -> n + 2) [A799 1, A799 2; A799 1, B799; A799 1, C799 2; B799, A799 2; B799, B799; B799, C799 2; C799 1, A799 2; C799 1, B799; C799 1, C799 2])
let () = M799_1.(go [B799 5; A799 5] (function B799 n -> n + 0 | A799 n -> n + 1) [B799 1, B799 2; B799 1, A799 2; A799 1, B799 2; A799 1, A799 2])
let () = print_newline ()

module M800_0 = struct type t = A800 of int | B800 | C800 of int end
module M800_1 = struct type t = B800 | C800 end
let () = M800_0.(go [A800 5; B800; C800 5] (function A800 n -> n + 0 | B800 -> 1 | C800 n -> n + 2) [A800 1, A800 2; A800 1, B800; A800 1, C800 2; B800, A800 2; B800, B800; B800, C800 2; C800 1, A800 2; C800 1, B800; C800 1, C800 2])
let () = M800_1.(go [B800; C800] (function B800 -> 0 | C800 -> 1) [B800, B800; B800, C800; C800, B800; C800, C800])
let () = print_newline ()

module M801_0 = struct type t = A801 of int | B801 | C801 of int end
module M801_1 = struct type t = B801 | C801 of int end
let () = M801_0.(go [A801 5; B801; C801 5] (function A801 n -> n + 0 | B801 -> 1 | C801 n -> n + 2) [A801 1, A801 2; A801 1, B801; A801 1, C801 2; B801, A801 2; B801, B801; B801, C801 2; C801 1, A801 2; C801 1, B801; C801 1, C801 2])
let () = M801_1.(go [B801; C801 5] (function B801 -> 0 | C801 n -> n + 1) [B801, B801; B801, C801 2; C801 1, B801; C801 1, C801 2])
let () = print_newline ()

module M802_0 = struct type t = A802 of int | B802 | C802 of int end
module M802_1 = struct type t = B802 of int | C802 end
let () = M802_0.(go [A802 5; B802; C802 5] (function A802 n -> n + 0 | B802 -> 1 | C802 n -> n + 2) [A802 1, A802 2; A802 1, B802; A802 1, C802 2; B802, A802 2; B802, B802; B802, C802 2; C802 1, A802 2; C802 1, B802; C802 1, C802 2])
let () = M802_1.(go [B802 5; C802] (function B802 n -> n + 0 | C802 -> 1) [B802 1, B802 2; B802 1, C802; C802, B802 2; C802, C802])
let () = print_newline ()

module M803_0 = struct type t = A803 of int | B803 | C803 of int end
module M803_1 = struct type t = B803 of int | C803 of int end
let () = M803_0.(go [A803 5; B803; C803 5] (function A803 n -> n + 0 | B803 -> 1 | C803 n -> n + 2) [A803 1, A803 2; A803 1, B803; A803 1, C803 2; B803, A803 2; B803, B803; B803, C803 2; C803 1, A803 2; C803 1, B803; C803 1, C803 2])
let () = M803_1.(go [B803 5; C803 5] (function B803 n -> n + 0 | C803 n -> n + 1) [B803 1, B803 2; B803 1, C803 2; C803 1, B803 2; C803 1, C803 2])
let () = print_newline ()

module M804_0 = struct type t = A804 of int | B804 | C804 of int end
module M804_1 = struct type t = C804 | A804 end
let () = M804_0.(go [A804 5; B804; C804 5] (function A804 n -> n + 0 | B804 -> 1 | C804 n -> n + 2) [A804 1, A804 2; A804 1, B804; A804 1, C804 2; B804, A804 2; B804, B804; B804, C804 2; C804 1, A804 2; C804 1, B804; C804 1, C804 2])
let () = M804_1.(go [C804; A804] (function C804 -> 0 | A804 -> 1) [C804, C804; C804, A804; A804, C804; A804, A804])
let () = print_newline ()

module M805_0 = struct type t = A805 of int | B805 | C805 of int end
module M805_1 = struct type t = C805 | A805 of int end
let () = M805_0.(go [A805 5; B805; C805 5] (function A805 n -> n + 0 | B805 -> 1 | C805 n -> n + 2) [A805 1, A805 2; A805 1, B805; A805 1, C805 2; B805, A805 2; B805, B805; B805, C805 2; C805 1, A805 2; C805 1, B805; C805 1, C805 2])
let () = M805_1.(go [C805; A805 5] (function C805 -> 0 | A805 n -> n + 1) [C805, C805; C805, A805 2; A805 1, C805; A805 1, A805 2])
let () = print_newline ()

module M806_0 = struct type t = A806 of int | B806 | C806 of int end
module M806_1 = struct type t = C806 of int | A806 end
let () = M806_0.(go [A806 5; B806; C806 5] (function A806 n -> n + 0 | B806 -> 1 | C806 n -> n + 2) [A806 1, A806 2; A806 1, B806; A806 1, C806 2; B806, A806 2; B806, B806; B806, C806 2; C806 1, A806 2; C806 1, B806; C806 1, C806 2])
let () = M806_1.(go [C806 5; A806] (function C806 n -> n + 0 | A806 -> 1) [C806 1, C806 2; C806 1, A806; A806, C806 2; A806, A806])
let () = print_newline ()

module M807_0 = struct type t = A807 of int | B807 | C807 of int end
module M807_1 = struct type t = C807 of int | A807 of int end
let () = M807_0.(go [A807 5; B807; C807 5] (function A807 n -> n + 0 | B807 -> 1 | C807 n -> n + 2) [A807 1, A807 2; A807 1, B807; B807, A807 2; B807, B807; B807, C807 2; C807 1, B807; C807 1, C807 2])
let () = M807_1.(go [C807 5; A807 5] (function C807 n -> n + 0 | A807 n -> n + 1) [C807 1, C807 2; A807 1, A807 2])
let () = print_newline ()

module M808_0 = struct type t = A808 of int | B808 | C808 of int end
module M808_1 = struct type t = C808 | B808 end
let () = M808_0.(go [A808 5; B808; C808 5] (function A808 n -> n + 0 | B808 -> 1 | C808 n -> n + 2) [A808 1, A808 2; A808 1, B808; A808 1, C808 2; B808, A808 2; B808, B808; B808, C808 2; C808 1, A808 2; C808 1, B808; C808 1, C808 2])
let () = M808_1.(go [C808; B808] (function C808 -> 0 | B808 -> 1) [C808, C808; C808, B808; B808, C808; B808, B808])
let () = print_newline ()

module M809_0 = struct type t = A809 of int | B809 | C809 of int end
module M809_1 = struct type t = C809 | B809 of int end
let () = M809_0.(go [A809 5; B809; C809 5] (function A809 n -> n + 0 | B809 -> 1 | C809 n -> n + 2) [A809 1, A809 2; A809 1, B809; A809 1, C809 2; B809, A809 2; B809, B809; B809, C809 2; C809 1, A809 2; C809 1, B809; C809 1, C809 2])
let () = M809_1.(go [C809; B809 5] (function C809 -> 0 | B809 n -> n + 1) [C809, C809; C809, B809 2; B809 1, C809; B809 1, B809 2])
let () = print_newline ()

module M810_0 = struct type t = A810 of int | B810 | C810 of int end
module M810_1 = struct type t = C810 of int | B810 end
let () = M810_0.(go [A810 5; B810; C810 5] (function A810 n -> n + 0 | B810 -> 1 | C810 n -> n + 2) [A810 1, A810 2; A810 1, B810; A810 1, C810 2; B810, A810 2; B810, B810; B810, C810 2; C810 1, A810 2; C810 1, B810; C810 1, C810 2])
let () = M810_1.(go [C810 5; B810] (function C810 n -> n + 0 | B810 -> 1) [C810 1, C810 2; C810 1, B810; B810, C810 2; B810, B810])
let () = print_newline ()

module M811_0 = struct type t = A811 of int | B811 | C811 of int end
module M811_1 = struct type t = C811 of int | B811 of int end
let () = M811_0.(go [A811 5; B811; C811 5] (function A811 n -> n + 0 | B811 -> 1 | C811 n -> n + 2) [A811 1, A811 2; A811 1, B811; A811 1, C811 2; B811, A811 2; B811, B811; B811, C811 2; C811 1, A811 2; C811 1, B811; C811 1, C811 2])
let () = M811_1.(go [C811 5; B811 5] (function C811 n -> n + 0 | B811 n -> n + 1) [C811 1, C811 2; C811 1, B811 2; B811 1, C811 2; B811 1, B811 2])
let () = print_newline ()

module M812_0 = struct type t = A812 of int | B812 | C812 of int end
module M812_1 = struct type t = A812 | B812 | C812 end
let () = M812_0.(go [A812 5; B812; C812 5] (function A812 n -> n + 0 | B812 -> 1 | C812 n -> n + 2) [A812 1, A812 2; A812 1, B812; A812 1, C812 2; B812, A812 2; B812, B812; B812, C812 2; C812 1, A812 2; C812 1, B812; C812 1, C812 2])
let () = M812_1.(go [A812; B812; C812] (function A812 -> 0 | B812 -> 1 | C812 -> 2) [A812, A812; A812, B812; A812, C812; B812, A812; B812, B812; B812, C812; C812, A812; C812, B812; C812, C812])
let () = print_newline ()

module M813_0 = struct type t = A813 of int | B813 | C813 of int end
module M813_1 = struct type t = A813 | B813 | C813 of int end
let () = M813_0.(go [A813 5; B813; C813 5] (function A813 n -> n + 0 | B813 -> 1 | C813 n -> n + 2) [A813 1, A813 2; A813 1, B813; A813 1, C813 2; B813, A813 2; B813, B813; B813, C813 2; C813 1, A813 2; C813 1, B813; C813 1, C813 2])
let () = M813_1.(go [A813; B813; C813 5] (function A813 -> 0 | B813 -> 1 | C813 n -> n + 2) [A813, A813; A813, B813; A813, C813 2; B813, A813; B813, B813; B813, C813 2; C813 1, A813; C813 1, B813; C813 1, C813 2])
let () = print_newline ()

module M814_0 = struct type t = A814 of int | B814 | C814 of int end
module M814_1 = struct type t = A814 | B814 of int | C814 end
let () = M814_0.(go [A814 5; B814; C814 5] (function A814 n -> n + 0 | B814 -> 1 | C814 n -> n + 2) [A814 1, A814 2; A814 1, B814; A814 1, C814 2; B814, A814 2; B814, B814; B814, C814 2; C814 1, A814 2; C814 1, B814; C814 1, C814 2])
let () = M814_1.(go [A814; B814 5; C814] (function A814 -> 0 | B814 n -> n + 1 | C814 -> 2) [A814, A814; A814, B814 2; A814, C814; B814 1, A814; B814 1, B814 2; B814 1, C814; C814, A814; C814, B814 2; C814, C814])
let () = print_newline ()

module M815_0 = struct type t = A815 of int | B815 | C815 of int end
module M815_1 = struct type t = A815 | B815 of int | C815 of int end
let () = M815_0.(go [A815 5; B815; C815 5] (function A815 n -> n + 0 | B815 -> 1 | C815 n -> n + 2) [A815 1, A815 2; A815 1, B815; A815 1, C815 2; B815, A815 2; B815, B815; B815, C815 2; C815 1, A815 2; C815 1, B815; C815 1, C815 2])
let () = M815_1.(go [A815; B815 5; C815 5] (function A815 -> 0 | B815 n -> n + 1 | C815 n -> n + 2) [A815, A815; A815, B815 2; A815, C815 2; B815 1, A815; B815 1, B815 2; B815 1, C815 2; C815 1, A815; C815 1, B815 2; C815 1, C815 2])
let () = print_newline ()

module M816_0 = struct type t = A816 of int | B816 | C816 of int end
module M816_1 = struct type t = A816 of int | B816 | C816 end
let () = M816_0.(go [A816 5; B816; C816 5] (function A816 n -> n + 0 | B816 -> 1 | C816 n -> n + 2) [A816 1, A816 2; A816 1, B816; A816 1, C816 2; B816, A816 2; B816, B816; B816, C816 2; C816 1, A816 2; C816 1, B816; C816 1, C816 2])
let () = M816_1.(go [A816 5; B816; C816] (function A816 n -> n + 0 | B816 -> 1 | C816 -> 2) [A816 1, A816 2; A816 1, B816; A816 1, C816; B816, A816 2; B816, B816; B816, C816; C816, A816 2; C816, B816; C816, C816])
let () = print_newline ()

module M817_0 = struct type t = A817 of int | B817 | C817 of int end
module M817_1 = struct type t = A817 of int | B817 | C817 of int end
let () = M817_0.(go [A817 5; B817; C817 5] (function A817 n -> n + 0 | B817 -> 1 | C817 n -> n + 2) [A817 1, A817 2; A817 1, B817; A817 1, C817 2; B817, A817 2; B817, B817; B817, C817 2; C817 1, A817 2; C817 1, B817; C817 1, C817 2])
let () = M817_1.(go [A817 5; B817; C817 5] (function A817 n -> n + 0 | B817 -> 1 | C817 n -> n + 2) [A817 1, A817 2; A817 1, B817; A817 1, C817 2; B817, A817 2; B817, B817; B817, C817 2; C817 1, A817 2; C817 1, B817; C817 1, C817 2])
let () = print_newline ()

module M818_0 = struct type t = A818 of int | B818 | C818 of int end
module M818_1 = struct type t = A818 of int | B818 of int | C818 end
let () = M818_0.(go [A818 5; B818; C818 5] (function A818 n -> n + 0 | B818 -> 1 | C818 n -> n + 2) [A818 1, A818 2; A818 1, B818; A818 1, C818 2; B818, A818 2; B818, B818; B818, C818 2; C818 1, A818 2; C818 1, B818; C818 1, C818 2])
let () = M818_1.(go [A818 5; B818 5; C818] (function A818 n -> n + 0 | B818 n -> n + 1 | C818 -> 2) [A818 1, A818 2; A818 1, B818 2; A818 1, C818; B818 1, A818 2; B818 1, B818 2; B818 1, C818; C818, A818 2; C818, B818 2; C818, C818])
let () = print_newline ()

module M819_0 = struct type t = A819 of int | B819 | C819 of int end
module M819_1 = struct type t = A819 of int | B819 of int | C819 of int end
let () = M819_0.(go [A819 5; B819; C819 5] (function A819 n -> n + 0 | B819 -> 1 | C819 n -> n + 2) [A819 1, A819 2; A819 1, B819; A819 1, C819 2; B819, A819 2; B819, B819; B819, C819 2; C819 1, A819 2; C819 1, B819; C819 1, C819 2])
let () = M819_1.(go [A819 5; B819 5; C819 5] (function A819 n -> n + 0 | B819 n -> n + 1 | C819 n -> n + 2) [A819 1, A819 2; A819 1, B819 2; A819 1, C819 2; B819 1, A819 2; B819 1, B819 2; B819 1, C819 2; C819 1, A819 2; C819 1, B819 2; C819 1, C819 2])
let () = print_newline ()

module M820_0 = struct type t = A820 of int | B820 | C820 of int end
module M820_1 = struct type t = A820 | C820 | B820 end
let () = M820_0.(go [A820 5; B820; C820 5] (function A820 n -> n + 0 | B820 -> 1 | C820 n -> n + 2) [A820 1, A820 2; A820 1, B820; A820 1, C820 2; B820, A820 2; B820, B820; B820, C820 2; C820 1, A820 2; C820 1, B820; C820 1, C820 2])
let () = M820_1.(go [A820; C820; B820] (function A820 -> 0 | C820 -> 1 | B820 -> 2) [A820, A820; A820, C820; A820, B820; C820, A820; C820, C820; C820, B820; B820, A820; B820, C820; B820, B820])
let () = print_newline ()

module M821_0 = struct type t = A821 of int | B821 | C821 of int end
module M821_1 = struct type t = A821 | C821 | B821 of int end
let () = M821_0.(go [A821 5; B821; C821 5] (function A821 n -> n + 0 | B821 -> 1 | C821 n -> n + 2) [A821 1, A821 2; A821 1, B821; A821 1, C821 2; B821, A821 2; B821, B821; B821, C821 2; C821 1, A821 2; C821 1, B821; C821 1, C821 2])
let () = M821_1.(go [A821; C821; B821 5] (function A821 -> 0 | C821 -> 1 | B821 n -> n + 2) [A821, A821; A821, C821; A821, B821 2; C821, A821; C821, C821; C821, B821 2; B821 1, A821; B821 1, C821; B821 1, B821 2])
let () = print_newline ()

module M822_0 = struct type t = A822 of int | B822 | C822 of int end
module M822_1 = struct type t = A822 | C822 of int | B822 end
let () = M822_0.(go [A822 5; B822; C822 5] (function A822 n -> n + 0 | B822 -> 1 | C822 n -> n + 2) [A822 1, A822 2; A822 1, B822; A822 1, C822 2; B822, A822 2; B822, B822; B822, C822 2; C822 1, A822 2; C822 1, B822; C822 1, C822 2])
let () = M822_1.(go [A822; C822 5; B822] (function A822 -> 0 | C822 n -> n + 1 | B822 -> 2) [A822, A822; A822, C822 2; A822, B822; C822 1, A822; C822 1, C822 2; C822 1, B822; B822, A822; B822, C822 2; B822, B822])
let () = print_newline ()

module M823_0 = struct type t = A823 of int | B823 | C823 of int end
module M823_1 = struct type t = A823 | C823 of int | B823 of int end
let () = M823_0.(go [A823 5; B823; C823 5] (function A823 n -> n + 0 | B823 -> 1 | C823 n -> n + 2) [A823 1, A823 2; A823 1, B823; A823 1, C823 2; B823, A823 2; B823, B823; B823, C823 2; C823 1, A823 2; C823 1, B823; C823 1, C823 2])
let () = M823_1.(go [A823; C823 5; B823 5] (function A823 -> 0 | C823 n -> n + 1 | B823 n -> n + 2) [A823, A823; A823, C823 2; A823, B823 2; C823 1, A823; C823 1, C823 2; C823 1, B823 2; B823 1, A823; B823 1, C823 2; B823 1, B823 2])
let () = print_newline ()

module M824_0 = struct type t = A824 of int | B824 | C824 of int end
module M824_1 = struct type t = A824 of int | C824 | B824 end
let () = M824_0.(go [A824 5; B824; C824 5] (function A824 n -> n + 0 | B824 -> 1 | C824 n -> n + 2) [A824 1, A824 2; A824 1, B824; A824 1, C824 2; B824, A824 2; B824, B824; B824, C824 2; C824 1, A824 2; C824 1, B824; C824 1, C824 2])
let () = M824_1.(go [A824 5; C824; B824] (function A824 n -> n + 0 | C824 -> 1 | B824 -> 2) [A824 1, A824 2; A824 1, C824; A824 1, B824; C824, A824 2; C824, C824; C824, B824; B824, A824 2; B824, C824; B824, B824])
let () = print_newline ()

module M825_0 = struct type t = A825 of int | B825 | C825 of int end
module M825_1 = struct type t = A825 of int | C825 | B825 of int end
let () = M825_0.(go [A825 5; B825; C825 5] (function A825 n -> n + 0 | B825 -> 1 | C825 n -> n + 2) [A825 1, A825 2; A825 1, B825; A825 1, C825 2; B825, A825 2; B825, B825; B825, C825 2; C825 1, A825 2; C825 1, B825; C825 1, C825 2])
let () = M825_1.(go [A825 5; C825; B825 5] (function A825 n -> n + 0 | C825 -> 1 | B825 n -> n + 2) [A825 1, A825 2; A825 1, C825; A825 1, B825 2; C825, A825 2; C825, C825; C825, B825 2; B825 1, A825 2; B825 1, C825; B825 1, B825 2])
let () = print_newline ()

module M826_0 = struct type t = A826 of int | B826 | C826 of int end
module M826_1 = struct type t = A826 of int | C826 of int | B826 end
let () = M826_0.(go [A826 5; B826; C826 5] (function A826 n -> n + 0 | B826 -> 1 | C826 n -> n + 2) [A826 1, A826 2; A826 1, B826; A826 1, C826 2; B826, A826 2; B826, B826; B826, C826 2; C826 1, A826 2; C826 1, B826; C826 1, C826 2])
let () = M826_1.(go [A826 5; C826 5; B826] (function A826 n -> n + 0 | C826 n -> n + 1 | B826 -> 2) [A826 1, A826 2; A826 1, C826 2; A826 1, B826; C826 1, A826 2; C826 1, C826 2; C826 1, B826; B826, A826 2; B826, C826 2; B826, B826])
let () = print_newline ()

module M827_0 = struct type t = A827 of int | B827 | C827 of int end
module M827_1 = struct type t = A827 of int | C827 of int | B827 of int end
let () = M827_0.(go [A827 5; B827; C827 5] (function A827 n -> n + 0 | B827 -> 1 | C827 n -> n + 2) [A827 1, A827 2; A827 1, B827; A827 1, C827 2; B827, A827 2; B827, B827; B827, C827 2; C827 1, A827 2; C827 1, B827; C827 1, C827 2])
let () = M827_1.(go [A827 5; C827 5; B827 5] (function A827 n -> n + 0 | C827 n -> n + 1 | B827 n -> n + 2) [A827 1, A827 2; A827 1, C827 2; A827 1, B827 2; C827 1, A827 2; C827 1, C827 2; C827 1, B827 2; B827 1, A827 2; B827 1, C827 2; B827 1, B827 2])
let () = print_newline ()

module M828_0 = struct type t = A828 of int | B828 | C828 of int end
module M828_1 = struct type t = B828 | A828 | C828 end
let () = M828_0.(go [A828 5; B828; C828 5] (function A828 n -> n + 0 | B828 -> 1 | C828 n -> n + 2) [A828 1, A828 2; A828 1, B828; A828 1, C828 2; B828, A828 2; B828, B828; B828, C828 2; C828 1, A828 2; C828 1, B828; C828 1, C828 2])
let () = M828_1.(go [B828; A828; C828] (function B828 -> 0 | A828 -> 1 | C828 -> 2) [B828, B828; B828, A828; B828, C828; A828, B828; A828, A828; A828, C828; C828, B828; C828, A828; C828, C828])
let () = print_newline ()

module M829_0 = struct type t = A829 of int | B829 | C829 of int end
module M829_1 = struct type t = B829 | A829 | C829 of int end
let () = M829_0.(go [A829 5; B829; C829 5] (function A829 n -> n + 0 | B829 -> 1 | C829 n -> n + 2) [A829 1, A829 2; A829 1, B829; A829 1, C829 2; B829, A829 2; B829, B829; B829, C829 2; C829 1, A829 2; C829 1, B829; C829 1, C829 2])
let () = M829_1.(go [B829; A829; C829 5] (function B829 -> 0 | A829 -> 1 | C829 n -> n + 2) [B829, B829; B829, A829; B829, C829 2; A829, B829; A829, A829; A829, C829 2; C829 1, B829; C829 1, A829; C829 1, C829 2])
let () = print_newline ()

module M830_0 = struct type t = A830 of int | B830 | C830 of int end
module M830_1 = struct type t = B830 | A830 of int | C830 end
let () = M830_0.(go [A830 5; B830; C830 5] (function A830 n -> n + 0 | B830 -> 1 | C830 n -> n + 2) [A830 1, A830 2; A830 1, B830; A830 1, C830 2; B830, A830 2; B830, B830; B830, C830 2; C830 1, A830 2; C830 1, B830; C830 1, C830 2])
let () = M830_1.(go [B830; A830 5; C830] (function B830 -> 0 | A830 n -> n + 1 | C830 -> 2) [B830, B830; B830, A830 2; B830, C830; A830 1, B830; A830 1, A830 2; A830 1, C830; C830, B830; C830, A830 2; C830, C830])
let () = print_newline ()

module M831_0 = struct type t = A831 of int | B831 | C831 of int end
module M831_1 = struct type t = B831 | A831 of int | C831 of int end
let () = M831_0.(go [A831 5; B831; C831 5] (function A831 n -> n + 0 | B831 -> 1 | C831 n -> n + 2) [A831 1, A831 2; A831 1, B831; A831 1, C831 2; B831, A831 2; B831, B831; B831, C831 2; C831 1, A831 2; C831 1, B831; C831 1, C831 2])
let () = M831_1.(go [B831; A831 5; C831 5] (function B831 -> 0 | A831 n -> n + 1 | C831 n -> n + 2) [B831, B831; B831, A831 2; B831, C831 2; A831 1, B831; A831 1, A831 2; A831 1, C831 2; C831 1, B831; C831 1, A831 2; C831 1, C831 2])
let () = print_newline ()

module M832_0 = struct type t = A832 of int | B832 | C832 of int end
module M832_1 = struct type t = B832 of int | A832 | C832 end
let () = M832_0.(go [A832 5; B832; C832 5] (function A832 n -> n + 0 | B832 -> 1 | C832 n -> n + 2) [A832 1, A832 2; A832 1, B832; A832 1, C832 2; B832, A832 2; B832, B832; B832, C832 2; C832 1, A832 2; C832 1, B832; C832 1, C832 2])
let () = M832_1.(go [B832 5; A832; C832] (function B832 n -> n + 0 | A832 -> 1 | C832 -> 2) [B832 1, B832 2; B832 1, A832; B832 1, C832; A832, B832 2; A832, A832; A832, C832; C832, B832 2; C832, A832; C832, C832])
let () = print_newline ()

module M833_0 = struct type t = A833 of int | B833 | C833 of int end
module M833_1 = struct type t = B833 of int | A833 | C833 of int end
let () = M833_0.(go [A833 5; B833; C833 5] (function A833 n -> n + 0 | B833 -> 1 | C833 n -> n + 2) [A833 1, A833 2; A833 1, B833; A833 1, C833 2; B833, A833 2; B833, B833; B833, C833 2; C833 1, A833 2; C833 1, B833; C833 1, C833 2])
let () = M833_1.(go [B833 5; A833; C833 5] (function B833 n -> n + 0 | A833 -> 1 | C833 n -> n + 2) [B833 1, B833 2; B833 1, A833; B833 1, C833 2; A833, B833 2; A833, A833; A833, C833 2; C833 1, B833 2; C833 1, A833; C833 1, C833 2])
let () = print_newline ()

module M834_0 = struct type t = A834 of int | B834 | C834 of int end
module M834_1 = struct type t = B834 of int | A834 of int | C834 end
let () = M834_0.(go [A834 5; B834; C834 5] (function A834 n -> n + 0 | B834 -> 1 | C834 n -> n + 2) [A834 1, A834 2; A834 1, B834; A834 1, C834 2; B834, A834 2; B834, B834; B834, C834 2; C834 1, A834 2; C834 1, B834; C834 1, C834 2])
let () = M834_1.(go [B834 5; A834 5; C834] (function B834 n -> n + 0 | A834 n -> n + 1 | C834 -> 2) [B834 1, B834 2; B834 1, A834 2; B834 1, C834; A834 1, B834 2; A834 1, A834 2; A834 1, C834; C834, B834 2; C834, A834 2; C834, C834])
let () = print_newline ()

module M835_0 = struct type t = A835 of int | B835 | C835 of int end
module M835_1 = struct type t = B835 of int | A835 of int | C835 of int end
let () = M835_0.(go [A835 5; B835; C835 5] (function A835 n -> n + 0 | B835 -> 1 | C835 n -> n + 2) [A835 1, A835 2; A835 1, B835; A835 1, C835 2; B835, A835 2; B835, B835; B835, C835 2; C835 1, A835 2; C835 1, B835; C835 1, C835 2])
let () = M835_1.(go [B835 5; A835 5; C835 5] (function B835 n -> n + 0 | A835 n -> n + 1 | C835 n -> n + 2) [B835 1, B835 2; B835 1, A835 2; B835 1, C835 2; A835 1, B835 2; A835 1, A835 2; A835 1, C835 2; C835 1, B835 2; C835 1, A835 2; C835 1, C835 2])
let () = print_newline ()

module M836_0 = struct type t = A836 of int | B836 | C836 of int end
module M836_1 = struct type t = B836 | C836 | A836 end
let () = M836_0.(go [A836 5; B836; C836 5] (function A836 n -> n + 0 | B836 -> 1 | C836 n -> n + 2) [A836 1, A836 2; A836 1, B836; A836 1, C836 2; B836, A836 2; B836, B836; B836, C836 2; C836 1, A836 2; C836 1, B836; C836 1, C836 2])
let () = M836_1.(go [B836; C836; A836] (function B836 -> 0 | C836 -> 1 | A836 -> 2) [B836, B836; B836, C836; B836, A836; C836, B836; C836, C836; C836, A836; A836, B836; A836, C836; A836, A836])
let () = print_newline ()

module M837_0 = struct type t = A837 of int | B837 | C837 of int end
module M837_1 = struct type t = B837 | C837 | A837 of int end
let () = M837_0.(go [A837 5; B837; C837 5] (function A837 n -> n + 0 | B837 -> 1 | C837 n -> n + 2) [A837 1, A837 2; A837 1, B837; A837 1, C837 2; B837, A837 2; B837, B837; B837, C837 2; C837 1, A837 2; C837 1, B837; C837 1, C837 2])
let () = M837_1.(go [B837; C837; A837 5] (function B837 -> 0 | C837 -> 1 | A837 n -> n + 2) [B837, B837; B837, C837; B837, A837 2; C837, B837; C837, C837; C837, A837 2; A837 1, B837; A837 1, C837; A837 1, A837 2])
let () = print_newline ()

module M838_0 = struct type t = A838 of int | B838 | C838 of int end
module M838_1 = struct type t = B838 | C838 of int | A838 end
let () = M838_0.(go [A838 5; B838; C838 5] (function A838 n -> n + 0 | B838 -> 1 | C838 n -> n + 2) [A838 1, A838 2; A838 1, B838; A838 1, C838 2; B838, A838 2; B838, B838; B838, C838 2; C838 1, A838 2; C838 1, B838; C838 1, C838 2])
let () = M838_1.(go [B838; C838 5; A838] (function B838 -> 0 | C838 n -> n + 1 | A838 -> 2) [B838, B838; B838, C838 2; B838, A838; C838 1, B838; C838 1, C838 2; C838 1, A838; A838, B838; A838, C838 2; A838, A838])
let () = print_newline ()

module M839_0 = struct type t = A839 of int | B839 | C839 of int end
module M839_1 = struct type t = B839 | C839 of int | A839 of int end
let () = M839_0.(go [A839 5; B839; C839 5] (function A839 n -> n + 0 | B839 -> 1 | C839 n -> n + 2) [A839 1, A839 2; A839 1, B839; B839, A839 2; B839, B839; B839, C839 2; C839 1, B839; C839 1, C839 2])
let () = M839_1.(go [B839; C839 5; A839 5] (function B839 -> 0 | C839 n -> n + 1 | A839 n -> n + 2) [B839, B839; B839, C839 2; B839, A839 2; C839 1, B839; C839 1, C839 2; A839 1, B839; A839 1, A839 2])
let () = print_newline ()

module M840_0 = struct type t = A840 of int | B840 | C840 of int end
module M840_1 = struct type t = B840 of int | C840 | A840 end
let () = M840_0.(go [A840 5; B840; C840 5] (function A840 n -> n + 0 | B840 -> 1 | C840 n -> n + 2) [A840 1, A840 2; A840 1, B840; A840 1, C840 2; B840, A840 2; B840, B840; B840, C840 2; C840 1, A840 2; C840 1, B840; C840 1, C840 2])
let () = M840_1.(go [B840 5; C840; A840] (function B840 n -> n + 0 | C840 -> 1 | A840 -> 2) [B840 1, B840 2; B840 1, C840; B840 1, A840; C840, B840 2; C840, C840; C840, A840; A840, B840 2; A840, C840; A840, A840])
let () = print_newline ()

module M841_0 = struct type t = A841 of int | B841 | C841 of int end
module M841_1 = struct type t = B841 of int | C841 | A841 of int end
let () = M841_0.(go [A841 5; B841; C841 5] (function A841 n -> n + 0 | B841 -> 1 | C841 n -> n + 2) [A841 1, A841 2; A841 1, B841; A841 1, C841 2; B841, A841 2; B841, B841; B841, C841 2; C841 1, A841 2; C841 1, B841; C841 1, C841 2])
let () = M841_1.(go [B841 5; C841; A841 5] (function B841 n -> n + 0 | C841 -> 1 | A841 n -> n + 2) [B841 1, B841 2; B841 1, C841; B841 1, A841 2; C841, B841 2; C841, C841; C841, A841 2; A841 1, B841 2; A841 1, C841; A841 1, A841 2])
let () = print_newline ()

module M842_0 = struct type t = A842 of int | B842 | C842 of int end
module M842_1 = struct type t = B842 of int | C842 of int | A842 end
let () = M842_0.(go [A842 5; B842; C842 5] (function A842 n -> n + 0 | B842 -> 1 | C842 n -> n + 2) [A842 1, A842 2; A842 1, B842; A842 1, C842 2; B842, A842 2; B842, B842; B842, C842 2; C842 1, A842 2; C842 1, B842; C842 1, C842 2])
let () = M842_1.(go [B842 5; C842 5; A842] (function B842 n -> n + 0 | C842 n -> n + 1 | A842 -> 2) [B842 1, B842 2; B842 1, C842 2; B842 1, A842; C842 1, B842 2; C842 1, C842 2; C842 1, A842; A842, B842 2; A842, C842 2; A842, A842])
let () = print_newline ()

module M843_0 = struct type t = A843 of int | B843 | C843 of int end
module M843_1 = struct type t = B843 of int | C843 of int | A843 of int end
let () = M843_0.(go [A843 5; B843; C843 5] (function A843 n -> n + 0 | B843 -> 1 | C843 n -> n + 2) [A843 1, A843 2; A843 1, B843; B843, A843 2; B843, B843; B843, C843 2; C843 1, B843; C843 1, C843 2])
let () = M843_1.(go [B843 5; C843 5; A843 5] (function B843 n -> n + 0 | C843 n -> n + 1 | A843 n -> n + 2) [B843 1, B843 2; B843 1, C843 2; B843 1, A843 2; C843 1, B843 2; C843 1, C843 2; A843 1, B843 2; A843 1, A843 2])
let () = print_newline ()

module M844_0 = struct type t = A844 of int | B844 | C844 of int end
module M844_1 = struct type t = C844 | A844 | B844 end
let () = M844_0.(go [A844 5; B844; C844 5] (function A844 n -> n + 0 | B844 -> 1 | C844 n -> n + 2) [A844 1, A844 2; A844 1, B844; A844 1, C844 2; B844, A844 2; B844, B844; B844, C844 2; C844 1, A844 2; C844 1, B844; C844 1, C844 2])
let () = M844_1.(go [C844; A844; B844] (function C844 -> 0 | A844 -> 1 | B844 -> 2) [C844, C844; C844, A844; C844, B844; A844, C844; A844, A844; A844, B844; B844, C844; B844, A844; B844, B844])
let () = print_newline ()

module M845_0 = struct type t = A845 of int | B845 | C845 of int end
module M845_1 = struct type t = C845 | A845 | B845 of int end
let () = M845_0.(go [A845 5; B845; C845 5] (function A845 n -> n + 0 | B845 -> 1 | C845 n -> n + 2) [A845 1, A845 2; A845 1, B845; A845 1, C845 2; B845, A845 2; B845, B845; B845, C845 2; C845 1, A845 2; C845 1, B845; C845 1, C845 2])
let () = M845_1.(go [C845; A845; B845 5] (function C845 -> 0 | A845 -> 1 | B845 n -> n + 2) [C845, C845; C845, A845; C845, B845 2; A845, C845; A845, A845; A845, B845 2; B845 1, C845; B845 1, A845; B845 1, B845 2])
let () = print_newline ()

module M846_0 = struct type t = A846 of int | B846 | C846 of int end
module M846_1 = struct type t = C846 | A846 of int | B846 end
let () = M846_0.(go [A846 5; B846; C846 5] (function A846 n -> n + 0 | B846 -> 1 | C846 n -> n + 2) [A846 1, A846 2; A846 1, B846; A846 1, C846 2; B846, A846 2; B846, B846; B846, C846 2; C846 1, A846 2; C846 1, B846; C846 1, C846 2])
let () = M846_1.(go [C846; A846 5; B846] (function C846 -> 0 | A846 n -> n + 1 | B846 -> 2) [C846, C846; C846, A846 2; C846, B846; A846 1, C846; A846 1, A846 2; A846 1, B846; B846, C846; B846, A846 2; B846, B846])
let () = print_newline ()

module M847_0 = struct type t = A847 of int | B847 | C847 of int end
module M847_1 = struct type t = C847 | A847 of int | B847 of int end
let () = M847_0.(go [A847 5; B847; C847 5] (function A847 n -> n + 0 | B847 -> 1 | C847 n -> n + 2) [A847 1, A847 2; A847 1, B847; A847 1, C847 2; B847, A847 2; B847, B847; B847, C847 2; C847 1, A847 2; C847 1, B847; C847 1, C847 2])
let () = M847_1.(go [C847; A847 5; B847 5] (function C847 -> 0 | A847 n -> n + 1 | B847 n -> n + 2) [C847, C847; C847, A847 2; C847, B847 2; A847 1, C847; A847 1, A847 2; A847 1, B847 2; B847 1, C847; B847 1, A847 2; B847 1, B847 2])
let () = print_newline ()

module M848_0 = struct type t = A848 of int | B848 | C848 of int end
module M848_1 = struct type t = C848 of int | A848 | B848 end
let () = M848_0.(go [A848 5; B848; C848 5] (function A848 n -> n + 0 | B848 -> 1 | C848 n -> n + 2) [A848 1, A848 2; A848 1, B848; A848 1, C848 2; B848, A848 2; B848, B848; B848, C848 2; C848 1, A848 2; C848 1, B848; C848 1, C848 2])
let () = M848_1.(go [C848 5; A848; B848] (function C848 n -> n + 0 | A848 -> 1 | B848 -> 2) [C848 1, C848 2; C848 1, A848; C848 1, B848; A848, C848 2; A848, A848; A848, B848; B848, C848 2; B848, A848; B848, B848])
let () = print_newline ()

module M849_0 = struct type t = A849 of int | B849 | C849 of int end
module M849_1 = struct type t = C849 of int | A849 | B849 of int end
let () = M849_0.(go [A849 5; B849; C849 5] (function A849 n -> n + 0 | B849 -> 1 | C849 n -> n + 2) [A849 1, A849 2; A849 1, B849; A849 1, C849 2; B849, A849 2; B849, B849; B849, C849 2; C849 1, A849 2; C849 1, B849; C849 1, C849 2])
let () = M849_1.(go [C849 5; A849; B849 5] (function C849 n -> n + 0 | A849 -> 1 | B849 n -> n + 2) [C849 1, C849 2; C849 1, A849; C849 1, B849 2; A849, C849 2; A849, A849; A849, B849 2; B849 1, C849 2; B849 1, A849; B849 1, B849 2])
let () = print_newline ()

module M850_0 = struct type t = A850 of int | B850 | C850 of int end
module M850_1 = struct type t = C850 of int | A850 of int | B850 end
let () = M850_0.(go [A850 5; B850; C850 5] (function A850 n -> n + 0 | B850 -> 1 | C850 n -> n + 2) [A850 1, A850 2; A850 1, B850; B850, A850 2; B850, B850; B850, C850 2; C850 1, B850; C850 1, C850 2])
let () = M850_1.(go [C850 5; A850 5; B850] (function C850 n -> n + 0 | A850 n -> n + 1 | B850 -> 2) [C850 1, C850 2; C850 1, B850; A850 1, A850 2; A850 1, B850; B850, C850 2; B850, A850 2; B850, B850])
let () = print_newline ()

module M851_0 = struct type t = A851 of int | B851 | C851 of int end
module M851_1 = struct type t = C851 of int | A851 of int | B851 of int end
let () = M851_0.(go [A851 5; B851; C851 5] (function A851 n -> n + 0 | B851 -> 1 | C851 n -> n + 2) [A851 1, A851 2; A851 1, B851; B851, A851 2; B851, B851; B851, C851 2; C851 1, B851; C851 1, C851 2])
let () = M851_1.(go [C851 5; A851 5; B851 5] (function C851 n -> n + 0 | A851 n -> n + 1 | B851 n -> n + 2) [C851 1, C851 2; C851 1, B851 2; A851 1, A851 2; A851 1, B851 2; B851 1, C851 2; B851 1, A851 2; B851 1, B851 2])
let () = print_newline ()

module M852_0 = struct type t = A852 of int | B852 | C852 of int end
module M852_1 = struct type t = C852 | B852 | A852 end
let () = M852_0.(go [A852 5; B852; C852 5] (function A852 n -> n + 0 | B852 -> 1 | C852 n -> n + 2) [A852 1, A852 2; A852 1, B852; A852 1, C852 2; B852, A852 2; B852, B852; B852, C852 2; C852 1, A852 2; C852 1, B852; C852 1, C852 2])
let () = M852_1.(go [C852; B852; A852] (function C852 -> 0 | B852 -> 1 | A852 -> 2) [C852, C852; C852, B852; C852, A852; B852, C852; B852, B852; B852, A852; A852, C852; A852, B852; A852, A852])
let () = print_newline ()

module M853_0 = struct type t = A853 of int | B853 | C853 of int end
module M853_1 = struct type t = C853 | B853 | A853 of int end
let () = M853_0.(go [A853 5; B853; C853 5] (function A853 n -> n + 0 | B853 -> 1 | C853 n -> n + 2) [A853 1, A853 2; A853 1, B853; A853 1, C853 2; B853, A853 2; B853, B853; B853, C853 2; C853 1, A853 2; C853 1, B853; C853 1, C853 2])
let () = M853_1.(go [C853; B853; A853 5] (function C853 -> 0 | B853 -> 1 | A853 n -> n + 2) [C853, C853; C853, B853; C853, A853 2; B853, C853; B853, B853; B853, A853 2; A853 1, C853; A853 1, B853; A853 1, A853 2])
let () = print_newline ()

module M854_0 = struct type t = A854 of int | B854 | C854 of int end
module M854_1 = struct type t = C854 | B854 of int | A854 end
let () = M854_0.(go [A854 5; B854; C854 5] (function A854 n -> n + 0 | B854 -> 1 | C854 n -> n + 2) [A854 1, A854 2; A854 1, B854; A854 1, C854 2; B854, A854 2; B854, B854; B854, C854 2; C854 1, A854 2; C854 1, B854; C854 1, C854 2])
let () = M854_1.(go [C854; B854 5; A854] (function C854 -> 0 | B854 n -> n + 1 | A854 -> 2) [C854, C854; C854, B854 2; C854, A854; B854 1, C854; B854 1, B854 2; B854 1, A854; A854, C854; A854, B854 2; A854, A854])
let () = print_newline ()

module M855_0 = struct type t = A855 of int | B855 | C855 of int end
module M855_1 = struct type t = C855 | B855 of int | A855 of int end
let () = M855_0.(go [A855 5; B855; C855 5] (function A855 n -> n + 0 | B855 -> 1 | C855 n -> n + 2) [A855 1, A855 2; A855 1, B855; A855 1, C855 2; B855, A855 2; B855, B855; B855, C855 2; C855 1, A855 2; C855 1, B855; C855 1, C855 2])
let () = M855_1.(go [C855; B855 5; A855 5] (function C855 -> 0 | B855 n -> n + 1 | A855 n -> n + 2) [C855, C855; C855, B855 2; C855, A855 2; B855 1, C855; B855 1, B855 2; B855 1, A855 2; A855 1, C855; A855 1, B855 2; A855 1, A855 2])
let () = print_newline ()

module M856_0 = struct type t = A856 of int | B856 | C856 of int end
module M856_1 = struct type t = C856 of int | B856 | A856 end
let () = M856_0.(go [A856 5; B856; C856 5] (function A856 n -> n + 0 | B856 -> 1 | C856 n -> n + 2) [A856 1, A856 2; A856 1, B856; A856 1, C856 2; B856, A856 2; B856, B856; B856, C856 2; C856 1, A856 2; C856 1, B856; C856 1, C856 2])
let () = M856_1.(go [C856 5; B856; A856] (function C856 n -> n + 0 | B856 -> 1 | A856 -> 2) [C856 1, C856 2; C856 1, B856; C856 1, A856; B856, C856 2; B856, B856; B856, A856; A856, C856 2; A856, B856; A856, A856])
let () = print_newline ()

module M857_0 = struct type t = A857 of int | B857 | C857 of int end
module M857_1 = struct type t = C857 of int | B857 | A857 of int end
let () = M857_0.(go [A857 5; B857; C857 5] (function A857 n -> n + 0 | B857 -> 1 | C857 n -> n + 2) [A857 1, A857 2; A857 1, B857; B857, A857 2; B857, B857; B857, C857 2; C857 1, B857; C857 1, C857 2])
let () = M857_1.(go [C857 5; B857; A857 5] (function C857 n -> n + 0 | B857 -> 1 | A857 n -> n + 2) [C857 1, C857 2; C857 1, B857; B857, C857 2; B857, B857; B857, A857 2; A857 1, B857; A857 1, A857 2])
let () = print_newline ()

module M858_0 = struct type t = A858 of int | B858 | C858 of int end
module M858_1 = struct type t = C858 of int | B858 of int | A858 end
let () = M858_0.(go [A858 5; B858; C858 5] (function A858 n -> n + 0 | B858 -> 1 | C858 n -> n + 2) [A858 1, A858 2; A858 1, B858; A858 1, C858 2; B858, A858 2; B858, B858; B858, C858 2; C858 1, A858 2; C858 1, B858; C858 1, C858 2])
let () = M858_1.(go [C858 5; B858 5; A858] (function C858 n -> n + 0 | B858 n -> n + 1 | A858 -> 2) [C858 1, C858 2; C858 1, B858 2; C858 1, A858; B858 1, C858 2; B858 1, B858 2; B858 1, A858; A858, C858 2; A858, B858 2; A858, A858])
let () = print_newline ()

module M859_0 = struct type t = A859 of int | B859 | C859 of int end
module M859_1 = struct type t = C859 of int | B859 of int | A859 of int end
let () = M859_0.(go [A859 5; B859; C859 5] (function A859 n -> n + 0 | B859 -> 1 | C859 n -> n + 2) [A859 1, A859 2; A859 1, B859; B859, A859 2; B859, B859; B859, C859 2; C859 1, B859; C859 1, C859 2])
let () = M859_1.(go [C859 5; B859 5; A859 5] (function C859 n -> n + 0 | B859 n -> n + 1 | A859 n -> n + 2) [C859 1, C859 2; C859 1, B859 2; B859 1, C859 2; B859 1, B859 2; B859 1, A859 2; A859 1, B859 2; A859 1, A859 2])
let () = print_newline ()

module M860_0 = struct type t = A860 of int | B860 of int | C860 end
module M860_1 = struct type t = A860 end
let () = M860_0.(go [A860 5; B860 5; C860] (function A860 n -> n + 0 | B860 n -> n + 1 | C860 -> 2) [A860 1, A860 2; A860 1, B860 2; A860 1, C860; B860 1, A860 2; B860 1, B860 2; B860 1, C860; C860, A860 2; C860, B860 2; C860, C860])
let () = M860_1.(go [A860] (function A860 -> 0) [A860, A860])
let () = print_newline ()

module M861_0 = struct type t = A861 of int | B861 of int | C861 end
module M861_1 = struct type t = A861 of int end
let () = M861_0.(go [A861 5; B861 5; C861] (function A861 n -> n + 0 | B861 n -> n + 1 | C861 -> 2) [A861 1, A861 2; A861 1, B861 2; A861 1, C861; B861 1, A861 2; B861 1, B861 2; B861 1, C861; C861, A861 2; C861, B861 2; C861, C861])
let () = M861_1.(go [A861 5] (function A861 n -> n + 0) [A861 1, A861 2])
let () = print_newline ()

module M862_0 = struct type t = A862 of int | B862 of int | C862 end
module M862_1 = struct type t = B862 end
let () = M862_0.(go [A862 5; B862 5; C862] (function A862 n -> n + 0 | B862 n -> n + 1 | C862 -> 2) [A862 1, A862 2; A862 1, B862 2; A862 1, C862; B862 1, A862 2; B862 1, B862 2; B862 1, C862; C862, A862 2; C862, B862 2; C862, C862])
let () = M862_1.(go [B862] (function B862 -> 0) [B862, B862])
let () = print_newline ()

module M863_0 = struct type t = A863 of int | B863 of int | C863 end
module M863_1 = struct type t = B863 of int end
let () = M863_0.(go [A863 5; B863 5; C863] (function A863 n -> n + 0 | B863 n -> n + 1 | C863 -> 2) [A863 1, A863 2; A863 1, B863 2; A863 1, C863; B863 1, A863 2; B863 1, B863 2; B863 1, C863; C863, A863 2; C863, B863 2; C863, C863])
let () = M863_1.(go [B863 5] (function B863 n -> n + 0) [B863 1, B863 2])
let () = print_newline ()

module M864_0 = struct type t = A864 of int | B864 of int | C864 end
module M864_1 = struct type t = C864 end
let () = M864_0.(go [A864 5; B864 5; C864] (function A864 n -> n + 0 | B864 n -> n + 1 | C864 -> 2) [A864 1, A864 2; A864 1, B864 2; A864 1, C864; B864 1, A864 2; B864 1, B864 2; B864 1, C864; C864, A864 2; C864, B864 2; C864, C864])
let () = M864_1.(go [C864] (function C864 -> 0) [C864, C864])
let () = print_newline ()

module M865_0 = struct type t = A865 of int | B865 of int | C865 end
module M865_1 = struct type t = C865 of int end
let () = M865_0.(go [A865 5; B865 5; C865] (function A865 n -> n + 0 | B865 n -> n + 1 | C865 -> 2) [A865 1, A865 2; A865 1, B865 2; A865 1, C865; B865 1, A865 2; B865 1, B865 2; B865 1, C865; C865, A865 2; C865, B865 2; C865, C865])
let () = M865_1.(go [C865 5] (function C865 n -> n + 0) [C865 1, C865 2])
let () = print_newline ()

module M866_0 = struct type t = A866 of int | B866 of int | C866 end
module M866_1 = struct type t = A866 | B866 end
let () = M866_0.(go [A866 5; B866 5; C866] (function A866 n -> n + 0 | B866 n -> n + 1 | C866 -> 2) [A866 1, A866 2; A866 1, B866 2; A866 1, C866; B866 1, A866 2; B866 1, B866 2; B866 1, C866; C866, A866 2; C866, B866 2; C866, C866])
let () = M866_1.(go [A866; B866] (function A866 -> 0 | B866 -> 1) [A866, A866; A866, B866; B866, A866; B866, B866])
let () = print_newline ()

module M867_0 = struct type t = A867 of int | B867 of int | C867 end
module M867_1 = struct type t = A867 | B867 of int end
let () = M867_0.(go [A867 5; B867 5; C867] (function A867 n -> n + 0 | B867 n -> n + 1 | C867 -> 2) [A867 1, A867 2; A867 1, B867 2; A867 1, C867; B867 1, A867 2; B867 1, B867 2; B867 1, C867; C867, A867 2; C867, B867 2; C867, C867])
let () = M867_1.(go [A867; B867 5] (function A867 -> 0 | B867 n -> n + 1) [A867, A867; A867, B867 2; B867 1, A867; B867 1, B867 2])
let () = print_newline ()

module M868_0 = struct type t = A868 of int | B868 of int | C868 end
module M868_1 = struct type t = A868 of int | B868 end
let () = M868_0.(go [A868 5; B868 5; C868] (function A868 n -> n + 0 | B868 n -> n + 1 | C868 -> 2) [A868 1, A868 2; A868 1, B868 2; A868 1, C868; B868 1, A868 2; B868 1, B868 2; B868 1, C868; C868, A868 2; C868, B868 2; C868, C868])
let () = M868_1.(go [A868 5; B868] (function A868 n -> n + 0 | B868 -> 1) [A868 1, A868 2; A868 1, B868; B868, A868 2; B868, B868])
let () = print_newline ()

module M869_0 = struct type t = A869 of int | B869 of int | C869 end
module M869_1 = struct type t = A869 of int | B869 of int end
let () = M869_0.(go [A869 5; B869 5; C869] (function A869 n -> n + 0 | B869 n -> n + 1 | C869 -> 2) [A869 1, A869 2; A869 1, B869 2; A869 1, C869; B869 1, A869 2; B869 1, B869 2; B869 1, C869; C869, A869 2; C869, B869 2; C869, C869])
let () = M869_1.(go [A869 5; B869 5] (function A869 n -> n + 0 | B869 n -> n + 1) [A869 1, A869 2; A869 1, B869 2; B869 1, A869 2; B869 1, B869 2])
let () = print_newline ()

module M870_0 = struct type t = A870 of int | B870 of int | C870 end
module M870_1 = struct type t = A870 | C870 end
let () = M870_0.(go [A870 5; B870 5; C870] (function A870 n -> n + 0 | B870 n -> n + 1 | C870 -> 2) [A870 1, A870 2; A870 1, B870 2; A870 1, C870; B870 1, A870 2; B870 1, B870 2; B870 1, C870; C870, A870 2; C870, B870 2; C870, C870])
let () = M870_1.(go [A870; C870] (function A870 -> 0 | C870 -> 1) [A870, A870; A870, C870; C870, A870; C870, C870])
let () = print_newline ()

module M871_0 = struct type t = A871 of int | B871 of int | C871 end
module M871_1 = struct type t = A871 | C871 of int end
let () = M871_0.(go [A871 5; B871 5; C871] (function A871 n -> n + 0 | B871 n -> n + 1 | C871 -> 2) [A871 1, A871 2; A871 1, B871 2; A871 1, C871; B871 1, A871 2; B871 1, B871 2; B871 1, C871; C871, A871 2; C871, B871 2; C871, C871])
let () = M871_1.(go [A871; C871 5] (function A871 -> 0 | C871 n -> n + 1) [A871, A871; A871, C871 2; C871 1, A871; C871 1, C871 2])
let () = print_newline ()

module M872_0 = struct type t = A872 of int | B872 of int | C872 end
module M872_1 = struct type t = A872 of int | C872 end
let () = M872_0.(go [A872 5; B872 5; C872] (function A872 n -> n + 0 | B872 n -> n + 1 | C872 -> 2) [A872 1, A872 2; A872 1, B872 2; A872 1, C872; B872 1, A872 2; B872 1, B872 2; B872 1, C872; C872, A872 2; C872, B872 2; C872, C872])
let () = M872_1.(go [A872 5; C872] (function A872 n -> n + 0 | C872 -> 1) [A872 1, A872 2; A872 1, C872; C872, A872 2; C872, C872])
let () = print_newline ()

module M873_0 = struct type t = A873 of int | B873 of int | C873 end
module M873_1 = struct type t = A873 of int | C873 of int end
let () = M873_0.(go [A873 5; B873 5; C873] (function A873 n -> n + 0 | B873 n -> n + 1 | C873 -> 2) [A873 1, A873 2; A873 1, B873 2; A873 1, C873; B873 1, A873 2; B873 1, B873 2; B873 1, C873; C873, A873 2; C873, B873 2; C873, C873])
let () = M873_1.(go [A873 5; C873 5] (function A873 n -> n + 0 | C873 n -> n + 1) [A873 1, A873 2; A873 1, C873 2; C873 1, A873 2; C873 1, C873 2])
let () = print_newline ()

module M874_0 = struct type t = A874 of int | B874 of int | C874 end
module M874_1 = struct type t = B874 | A874 end
let () = M874_0.(go [A874 5; B874 5; C874] (function A874 n -> n + 0 | B874 n -> n + 1 | C874 -> 2) [A874 1, A874 2; A874 1, B874 2; A874 1, C874; B874 1, A874 2; B874 1, B874 2; B874 1, C874; C874, A874 2; C874, B874 2; C874, C874])
let () = M874_1.(go [B874; A874] (function B874 -> 0 | A874 -> 1) [B874, B874; B874, A874; A874, B874; A874, A874])
let () = print_newline ()

module M875_0 = struct type t = A875 of int | B875 of int | C875 end
module M875_1 = struct type t = B875 | A875 of int end
let () = M875_0.(go [A875 5; B875 5; C875] (function A875 n -> n + 0 | B875 n -> n + 1 | C875 -> 2) [A875 1, A875 2; A875 1, B875 2; A875 1, C875; B875 1, A875 2; B875 1, B875 2; B875 1, C875; C875, A875 2; C875, B875 2; C875, C875])
let () = M875_1.(go [B875; A875 5] (function B875 -> 0 | A875 n -> n + 1) [B875, B875; B875, A875 2; A875 1, B875; A875 1, A875 2])
let () = print_newline ()

module M876_0 = struct type t = A876 of int | B876 of int | C876 end
module M876_1 = struct type t = B876 of int | A876 end
let () = M876_0.(go [A876 5; B876 5; C876] (function A876 n -> n + 0 | B876 n -> n + 1 | C876 -> 2) [A876 1, A876 2; A876 1, B876 2; A876 1, C876; B876 1, A876 2; B876 1, B876 2; B876 1, C876; C876, A876 2; C876, B876 2; C876, C876])
let () = M876_1.(go [B876 5; A876] (function B876 n -> n + 0 | A876 -> 1) [B876 1, B876 2; B876 1, A876; A876, B876 2; A876, A876])
let () = print_newline ()

module M877_0 = struct type t = A877 of int | B877 of int | C877 end
module M877_1 = struct type t = B877 of int | A877 of int end
let () = M877_0.(go [A877 5; B877 5; C877] (function A877 n -> n + 0 | B877 n -> n + 1 | C877 -> 2) [A877 1, A877 2; A877 1, C877; B877 1, B877 2; B877 1, C877; C877, A877 2; C877, B877 2; C877, C877])
let () = M877_1.(go [B877 5; A877 5] (function B877 n -> n + 0 | A877 n -> n + 1) [B877 1, B877 2; A877 1, A877 2])
let () = print_newline ()

module M878_0 = struct type t = A878 of int | B878 of int | C878 end
module M878_1 = struct type t = B878 | C878 end
let () = M878_0.(go [A878 5; B878 5; C878] (function A878 n -> n + 0 | B878 n -> n + 1 | C878 -> 2) [A878 1, A878 2; A878 1, B878 2; A878 1, C878; B878 1, A878 2; B878 1, B878 2; B878 1, C878; C878, A878 2; C878, B878 2; C878, C878])
let () = M878_1.(go [B878; C878] (function B878 -> 0 | C878 -> 1) [B878, B878; B878, C878; C878, B878; C878, C878])
let () = print_newline ()

module M879_0 = struct type t = A879 of int | B879 of int | C879 end
module M879_1 = struct type t = B879 | C879 of int end
let () = M879_0.(go [A879 5; B879 5; C879] (function A879 n -> n + 0 | B879 n -> n + 1 | C879 -> 2) [A879 1, A879 2; A879 1, B879 2; A879 1, C879; B879 1, A879 2; B879 1, B879 2; B879 1, C879; C879, A879 2; C879, B879 2; C879, C879])
let () = M879_1.(go [B879; C879 5] (function B879 -> 0 | C879 n -> n + 1) [B879, B879; B879, C879 2; C879 1, B879; C879 1, C879 2])
let () = print_newline ()

module M880_0 = struct type t = A880 of int | B880 of int | C880 end
module M880_1 = struct type t = B880 of int | C880 end
let () = M880_0.(go [A880 5; B880 5; C880] (function A880 n -> n + 0 | B880 n -> n + 1 | C880 -> 2) [A880 1, A880 2; A880 1, B880 2; A880 1, C880; B880 1, A880 2; B880 1, B880 2; B880 1, C880; C880, A880 2; C880, B880 2; C880, C880])
let () = M880_1.(go [B880 5; C880] (function B880 n -> n + 0 | C880 -> 1) [B880 1, B880 2; B880 1, C880; C880, B880 2; C880, C880])
let () = print_newline ()

module M881_0 = struct type t = A881 of int | B881 of int | C881 end
module M881_1 = struct type t = B881 of int | C881 of int end
let () = M881_0.(go [A881 5; B881 5; C881] (function A881 n -> n + 0 | B881 n -> n + 1 | C881 -> 2) [A881 1, A881 2; A881 1, B881 2; A881 1, C881; B881 1, A881 2; B881 1, B881 2; B881 1, C881; C881, A881 2; C881, B881 2; C881, C881])
let () = M881_1.(go [B881 5; C881 5] (function B881 n -> n + 0 | C881 n -> n + 1) [B881 1, B881 2; B881 1, C881 2; C881 1, B881 2; C881 1, C881 2])
let () = print_newline ()

module M882_0 = struct type t = A882 of int | B882 of int | C882 end
module M882_1 = struct type t = C882 | A882 end
let () = M882_0.(go [A882 5; B882 5; C882] (function A882 n -> n + 0 | B882 n -> n + 1 | C882 -> 2) [A882 1, A882 2; A882 1, B882 2; A882 1, C882; B882 1, A882 2; B882 1, B882 2; B882 1, C882; C882, A882 2; C882, B882 2; C882, C882])
let () = M882_1.(go [C882; A882] (function C882 -> 0 | A882 -> 1) [C882, C882; C882, A882; A882, C882; A882, A882])
let () = print_newline ()

module M883_0 = struct type t = A883 of int | B883 of int | C883 end
module M883_1 = struct type t = C883 | A883 of int end
let () = M883_0.(go [A883 5; B883 5; C883] (function A883 n -> n + 0 | B883 n -> n + 1 | C883 -> 2) [A883 1, A883 2; A883 1, B883 2; A883 1, C883; B883 1, A883 2; B883 1, B883 2; B883 1, C883; C883, A883 2; C883, B883 2; C883, C883])
let () = M883_1.(go [C883; A883 5] (function C883 -> 0 | A883 n -> n + 1) [C883, C883; C883, A883 2; A883 1, C883; A883 1, A883 2])
let () = print_newline ()

module M884_0 = struct type t = A884 of int | B884 of int | C884 end
module M884_1 = struct type t = C884 of int | A884 end
let () = M884_0.(go [A884 5; B884 5; C884] (function A884 n -> n + 0 | B884 n -> n + 1 | C884 -> 2) [A884 1, A884 2; A884 1, B884 2; A884 1, C884; B884 1, A884 2; B884 1, B884 2; B884 1, C884; C884, A884 2; C884, B884 2; C884, C884])
let () = M884_1.(go [C884 5; A884] (function C884 n -> n + 0 | A884 -> 1) [C884 1, C884 2; C884 1, A884; A884, C884 2; A884, A884])
let () = print_newline ()

module M885_0 = struct type t = A885 of int | B885 of int | C885 end
module M885_1 = struct type t = C885 of int | A885 of int end
let () = M885_0.(go [A885 5; B885 5; C885] (function A885 n -> n + 0 | B885 n -> n + 1 | C885 -> 2) [A885 1, A885 2; A885 1, B885 2; A885 1, C885; B885 1, A885 2; B885 1, B885 2; B885 1, C885; C885, A885 2; C885, B885 2; C885, C885])
let () = M885_1.(go [C885 5; A885 5] (function C885 n -> n + 0 | A885 n -> n + 1) [C885 1, C885 2; C885 1, A885 2; A885 1, C885 2; A885 1, A885 2])
let () = print_newline ()

module M886_0 = struct type t = A886 of int | B886 of int | C886 end
module M886_1 = struct type t = C886 | B886 end
let () = M886_0.(go [A886 5; B886 5; C886] (function A886 n -> n + 0 | B886 n -> n + 1 | C886 -> 2) [A886 1, A886 2; A886 1, B886 2; A886 1, C886; B886 1, A886 2; B886 1, B886 2; B886 1, C886; C886, A886 2; C886, B886 2; C886, C886])
let () = M886_1.(go [C886; B886] (function C886 -> 0 | B886 -> 1) [C886, C886; C886, B886; B886, C886; B886, B886])
let () = print_newline ()

module M887_0 = struct type t = A887 of int | B887 of int | C887 end
module M887_1 = struct type t = C887 | B887 of int end
let () = M887_0.(go [A887 5; B887 5; C887] (function A887 n -> n + 0 | B887 n -> n + 1 | C887 -> 2) [A887 1, A887 2; A887 1, B887 2; A887 1, C887; B887 1, A887 2; B887 1, B887 2; B887 1, C887; C887, A887 2; C887, B887 2; C887, C887])
let () = M887_1.(go [C887; B887 5] (function C887 -> 0 | B887 n -> n + 1) [C887, C887; C887, B887 2; B887 1, C887; B887 1, B887 2])
let () = print_newline ()

module M888_0 = struct type t = A888 of int | B888 of int | C888 end
module M888_1 = struct type t = C888 of int | B888 end
let () = M888_0.(go [A888 5; B888 5; C888] (function A888 n -> n + 0 | B888 n -> n + 1 | C888 -> 2) [A888 1, A888 2; A888 1, B888 2; A888 1, C888; B888 1, A888 2; B888 1, B888 2; B888 1, C888; C888, A888 2; C888, B888 2; C888, C888])
let () = M888_1.(go [C888 5; B888] (function C888 n -> n + 0 | B888 -> 1) [C888 1, C888 2; C888 1, B888; B888, C888 2; B888, B888])
let () = print_newline ()

module M889_0 = struct type t = A889 of int | B889 of int | C889 end
module M889_1 = struct type t = C889 of int | B889 of int end
let () = M889_0.(go [A889 5; B889 5; C889] (function A889 n -> n + 0 | B889 n -> n + 1 | C889 -> 2) [A889 1, A889 2; A889 1, B889 2; A889 1, C889; B889 1, A889 2; B889 1, B889 2; B889 1, C889; C889, A889 2; C889, B889 2; C889, C889])
let () = M889_1.(go [C889 5; B889 5] (function C889 n -> n + 0 | B889 n -> n + 1) [C889 1, C889 2; C889 1, B889 2; B889 1, C889 2; B889 1, B889 2])
let () = print_newline ()

module M890_0 = struct type t = A890 of int | B890 of int | C890 end
module M890_1 = struct type t = A890 | B890 | C890 end
let () = M890_0.(go [A890 5; B890 5; C890] (function A890 n -> n + 0 | B890 n -> n + 1 | C890 -> 2) [A890 1, A890 2; A890 1, B890 2; A890 1, C890; B890 1, A890 2; B890 1, B890 2; B890 1, C890; C890, A890 2; C890, B890 2; C890, C890])
let () = M890_1.(go [A890; B890; C890] (function A890 -> 0 | B890 -> 1 | C890 -> 2) [A890, A890; A890, B890; A890, C890; B890, A890; B890, B890; B890, C890; C890, A890; C890, B890; C890, C890])
let () = print_newline ()

module M891_0 = struct type t = A891 of int | B891 of int | C891 end
module M891_1 = struct type t = A891 | B891 | C891 of int end
let () = M891_0.(go [A891 5; B891 5; C891] (function A891 n -> n + 0 | B891 n -> n + 1 | C891 -> 2) [A891 1, A891 2; A891 1, B891 2; A891 1, C891; B891 1, A891 2; B891 1, B891 2; B891 1, C891; C891, A891 2; C891, B891 2; C891, C891])
let () = M891_1.(go [A891; B891; C891 5] (function A891 -> 0 | B891 -> 1 | C891 n -> n + 2) [A891, A891; A891, B891; A891, C891 2; B891, A891; B891, B891; B891, C891 2; C891 1, A891; C891 1, B891; C891 1, C891 2])
let () = print_newline ()

module M892_0 = struct type t = A892 of int | B892 of int | C892 end
module M892_1 = struct type t = A892 | B892 of int | C892 end
let () = M892_0.(go [A892 5; B892 5; C892] (function A892 n -> n + 0 | B892 n -> n + 1 | C892 -> 2) [A892 1, A892 2; A892 1, B892 2; A892 1, C892; B892 1, A892 2; B892 1, B892 2; B892 1, C892; C892, A892 2; C892, B892 2; C892, C892])
let () = M892_1.(go [A892; B892 5; C892] (function A892 -> 0 | B892 n -> n + 1 | C892 -> 2) [A892, A892; A892, B892 2; A892, C892; B892 1, A892; B892 1, B892 2; B892 1, C892; C892, A892; C892, B892 2; C892, C892])
let () = print_newline ()

module M893_0 = struct type t = A893 of int | B893 of int | C893 end
module M893_1 = struct type t = A893 | B893 of int | C893 of int end
let () = M893_0.(go [A893 5; B893 5; C893] (function A893 n -> n + 0 | B893 n -> n + 1 | C893 -> 2) [A893 1, A893 2; A893 1, B893 2; A893 1, C893; B893 1, A893 2; B893 1, B893 2; B893 1, C893; C893, A893 2; C893, B893 2; C893, C893])
let () = M893_1.(go [A893; B893 5; C893 5] (function A893 -> 0 | B893 n -> n + 1 | C893 n -> n + 2) [A893, A893; A893, B893 2; A893, C893 2; B893 1, A893; B893 1, B893 2; B893 1, C893 2; C893 1, A893; C893 1, B893 2; C893 1, C893 2])
let () = print_newline ()

module M894_0 = struct type t = A894 of int | B894 of int | C894 end
module M894_1 = struct type t = A894 of int | B894 | C894 end
let () = M894_0.(go [A894 5; B894 5; C894] (function A894 n -> n + 0 | B894 n -> n + 1 | C894 -> 2) [A894 1, A894 2; A894 1, B894 2; A894 1, C894; B894 1, A894 2; B894 1, B894 2; B894 1, C894; C894, A894 2; C894, B894 2; C894, C894])
let () = M894_1.(go [A894 5; B894; C894] (function A894 n -> n + 0 | B894 -> 1 | C894 -> 2) [A894 1, A894 2; A894 1, B894; A894 1, C894; B894, A894 2; B894, B894; B894, C894; C894, A894 2; C894, B894; C894, C894])
let () = print_newline ()

module M895_0 = struct type t = A895 of int | B895 of int | C895 end
module M895_1 = struct type t = A895 of int | B895 | C895 of int end
let () = M895_0.(go [A895 5; B895 5; C895] (function A895 n -> n + 0 | B895 n -> n + 1 | C895 -> 2) [A895 1, A895 2; A895 1, B895 2; A895 1, C895; B895 1, A895 2; B895 1, B895 2; B895 1, C895; C895, A895 2; C895, B895 2; C895, C895])
let () = M895_1.(go [A895 5; B895; C895 5] (function A895 n -> n + 0 | B895 -> 1 | C895 n -> n + 2) [A895 1, A895 2; A895 1, B895; A895 1, C895 2; B895, A895 2; B895, B895; B895, C895 2; C895 1, A895 2; C895 1, B895; C895 1, C895 2])
let () = print_newline ()

module M896_0 = struct type t = A896 of int | B896 of int | C896 end
module M896_1 = struct type t = A896 of int | B896 of int | C896 end
let () = M896_0.(go [A896 5; B896 5; C896] (function A896 n -> n + 0 | B896 n -> n + 1 | C896 -> 2) [A896 1, A896 2; A896 1, B896 2; A896 1, C896; B896 1, A896 2; B896 1, B896 2; B896 1, C896; C896, A896 2; C896, B896 2; C896, C896])
let () = M896_1.(go [A896 5; B896 5; C896] (function A896 n -> n + 0 | B896 n -> n + 1 | C896 -> 2) [A896 1, A896 2; A896 1, B896 2; A896 1, C896; B896 1, A896 2; B896 1, B896 2; B896 1, C896; C896, A896 2; C896, B896 2; C896, C896])
let () = print_newline ()

module M897_0 = struct type t = A897 of int | B897 of int | C897 end
module M897_1 = struct type t = A897 of int | B897 of int | C897 of int end
let () = M897_0.(go [A897 5; B897 5; C897] (function A897 n -> n + 0 | B897 n -> n + 1 | C897 -> 2) [A897 1, A897 2; A897 1, B897 2; A897 1, C897; B897 1, A897 2; B897 1, B897 2; B897 1, C897; C897, A897 2; C897, B897 2; C897, C897])
let () = M897_1.(go [A897 5; B897 5; C897 5] (function A897 n -> n + 0 | B897 n -> n + 1 | C897 n -> n + 2) [A897 1, A897 2; A897 1, B897 2; A897 1, C897 2; B897 1, A897 2; B897 1, B897 2; B897 1, C897 2; C897 1, A897 2; C897 1, B897 2; C897 1, C897 2])
let () = print_newline ()

module M898_0 = struct type t = A898 of int | B898 of int | C898 end
module M898_1 = struct type t = A898 | C898 | B898 end
let () = M898_0.(go [A898 5; B898 5; C898] (function A898 n -> n + 0 | B898 n -> n + 1 | C898 -> 2) [A898 1, A898 2; A898 1, B898 2; A898 1, C898; B898 1, A898 2; B898 1, B898 2; B898 1, C898; C898, A898 2; C898, B898 2; C898, C898])
let () = M898_1.(go [A898; C898; B898] (function A898 -> 0 | C898 -> 1 | B898 -> 2) [A898, A898; A898, C898; A898, B898; C898, A898; C898, C898; C898, B898; B898, A898; B898, C898; B898, B898])
let () = print_newline ()

module M899_0 = struct type t = A899 of int | B899 of int | C899 end
module M899_1 = struct type t = A899 | C899 | B899 of int end
let () = M899_0.(go [A899 5; B899 5; C899] (function A899 n -> n + 0 | B899 n -> n + 1 | C899 -> 2) [A899 1, A899 2; A899 1, B899 2; A899 1, C899; B899 1, A899 2; B899 1, B899 2; B899 1, C899; C899, A899 2; C899, B899 2; C899, C899])
let () = M899_1.(go [A899; C899; B899 5] (function A899 -> 0 | C899 -> 1 | B899 n -> n + 2) [A899, A899; A899, C899; A899, B899 2; C899, A899; C899, C899; C899, B899 2; B899 1, A899; B899 1, C899; B899 1, B899 2])
let () = print_newline ()

module M900_0 = struct type t = A900 of int | B900 of int | C900 end
module M900_1 = struct type t = A900 | C900 of int | B900 end
let () = M900_0.(go [A900 5; B900 5; C900] (function A900 n -> n + 0 | B900 n -> n + 1 | C900 -> 2) [A900 1, A900 2; A900 1, B900 2; A900 1, C900; B900 1, A900 2; B900 1, B900 2; B900 1, C900; C900, A900 2; C900, B900 2; C900, C900])
let () = M900_1.(go [A900; C900 5; B900] (function A900 -> 0 | C900 n -> n + 1 | B900 -> 2) [A900, A900; A900, C900 2; A900, B900; C900 1, A900; C900 1, C900 2; C900 1, B900; B900, A900; B900, C900 2; B900, B900])
let () = print_newline ()

module M901_0 = struct type t = A901 of int | B901 of int | C901 end
module M901_1 = struct type t = A901 | C901 of int | B901 of int end
let () = M901_0.(go [A901 5; B901 5; C901] (function A901 n -> n + 0 | B901 n -> n + 1 | C901 -> 2) [A901 1, A901 2; A901 1, B901 2; A901 1, C901; B901 1, A901 2; B901 1, B901 2; B901 1, C901; C901, A901 2; C901, B901 2; C901, C901])
let () = M901_1.(go [A901; C901 5; B901 5] (function A901 -> 0 | C901 n -> n + 1 | B901 n -> n + 2) [A901, A901; A901, C901 2; A901, B901 2; C901 1, A901; C901 1, C901 2; C901 1, B901 2; B901 1, A901; B901 1, C901 2; B901 1, B901 2])
let () = print_newline ()

module M902_0 = struct type t = A902 of int | B902 of int | C902 end
module M902_1 = struct type t = A902 of int | C902 | B902 end
let () = M902_0.(go [A902 5; B902 5; C902] (function A902 n -> n + 0 | B902 n -> n + 1 | C902 -> 2) [A902 1, A902 2; A902 1, B902 2; A902 1, C902; B902 1, A902 2; B902 1, B902 2; B902 1, C902; C902, A902 2; C902, B902 2; C902, C902])
let () = M902_1.(go [A902 5; C902; B902] (function A902 n -> n + 0 | C902 -> 1 | B902 -> 2) [A902 1, A902 2; A902 1, C902; A902 1, B902; C902, A902 2; C902, C902; C902, B902; B902, A902 2; B902, C902; B902, B902])
let () = print_newline ()

module M903_0 = struct type t = A903 of int | B903 of int | C903 end
module M903_1 = struct type t = A903 of int | C903 | B903 of int end
let () = M903_0.(go [A903 5; B903 5; C903] (function A903 n -> n + 0 | B903 n -> n + 1 | C903 -> 2) [A903 1, A903 2; A903 1, B903 2; A903 1, C903; B903 1, A903 2; B903 1, B903 2; B903 1, C903; C903, A903 2; C903, B903 2; C903, C903])
let () = M903_1.(go [A903 5; C903; B903 5] (function A903 n -> n + 0 | C903 -> 1 | B903 n -> n + 2) [A903 1, A903 2; A903 1, C903; A903 1, B903 2; C903, A903 2; C903, C903; C903, B903 2; B903 1, A903 2; B903 1, C903; B903 1, B903 2])
let () = print_newline ()

module M904_0 = struct type t = A904 of int | B904 of int | C904 end
module M904_1 = struct type t = A904 of int | C904 of int | B904 end
let () = M904_0.(go [A904 5; B904 5; C904] (function A904 n -> n + 0 | B904 n -> n + 1 | C904 -> 2) [A904 1, A904 2; A904 1, B904 2; A904 1, C904; B904 1, A904 2; B904 1, B904 2; B904 1, C904; C904, A904 2; C904, B904 2; C904, C904])
let () = M904_1.(go [A904 5; C904 5; B904] (function A904 n -> n + 0 | C904 n -> n + 1 | B904 -> 2) [A904 1, A904 2; A904 1, C904 2; A904 1, B904; C904 1, A904 2; C904 1, C904 2; C904 1, B904; B904, A904 2; B904, C904 2; B904, B904])
let () = print_newline ()

module M905_0 = struct type t = A905 of int | B905 of int | C905 end
module M905_1 = struct type t = A905 of int | C905 of int | B905 of int end
let () = M905_0.(go [A905 5; B905 5; C905] (function A905 n -> n + 0 | B905 n -> n + 1 | C905 -> 2) [A905 1, A905 2; A905 1, B905 2; A905 1, C905; B905 1, A905 2; B905 1, B905 2; B905 1, C905; C905, A905 2; C905, B905 2; C905, C905])
let () = M905_1.(go [A905 5; C905 5; B905 5] (function A905 n -> n + 0 | C905 n -> n + 1 | B905 n -> n + 2) [A905 1, A905 2; A905 1, C905 2; A905 1, B905 2; C905 1, A905 2; C905 1, C905 2; C905 1, B905 2; B905 1, A905 2; B905 1, C905 2; B905 1, B905 2])
let () = print_newline ()

module M906_0 = struct type t = A906 of int | B906 of int | C906 end
module M906_1 = struct type t = B906 | A906 | C906 end
let () = M906_0.(go [A906 5; B906 5; C906] (function A906 n -> n + 0 | B906 n -> n + 1 | C906 -> 2) [A906 1, A906 2; A906 1, B906 2; A906 1, C906; B906 1, A906 2; B906 1, B906 2; B906 1, C906; C906, A906 2; C906, B906 2; C906, C906])
let () = M906_1.(go [B906; A906; C906] (function B906 -> 0 | A906 -> 1 | C906 -> 2) [B906, B906; B906, A906; B906, C906; A906, B906; A906, A906; A906, C906; C906, B906; C906, A906; C906, C906])
let () = print_newline ()

module M907_0 = struct type t = A907 of int | B907 of int | C907 end
module M907_1 = struct type t = B907 | A907 | C907 of int end
let () = M907_0.(go [A907 5; B907 5; C907] (function A907 n -> n + 0 | B907 n -> n + 1 | C907 -> 2) [A907 1, A907 2; A907 1, B907 2; A907 1, C907; B907 1, A907 2; B907 1, B907 2; B907 1, C907; C907, A907 2; C907, B907 2; C907, C907])
let () = M907_1.(go [B907; A907; C907 5] (function B907 -> 0 | A907 -> 1 | C907 n -> n + 2) [B907, B907; B907, A907; B907, C907 2; A907, B907; A907, A907; A907, C907 2; C907 1, B907; C907 1, A907; C907 1, C907 2])
let () = print_newline ()

module M908_0 = struct type t = A908 of int | B908 of int | C908 end
module M908_1 = struct type t = B908 | A908 of int | C908 end
let () = M908_0.(go [A908 5; B908 5; C908] (function A908 n -> n + 0 | B908 n -> n + 1 | C908 -> 2) [A908 1, A908 2; A908 1, B908 2; A908 1, C908; B908 1, A908 2; B908 1, B908 2; B908 1, C908; C908, A908 2; C908, B908 2; C908, C908])
let () = M908_1.(go [B908; A908 5; C908] (function B908 -> 0 | A908 n -> n + 1 | C908 -> 2) [B908, B908; B908, A908 2; B908, C908; A908 1, B908; A908 1, A908 2; A908 1, C908; C908, B908; C908, A908 2; C908, C908])
let () = print_newline ()

module M909_0 = struct type t = A909 of int | B909 of int | C909 end
module M909_1 = struct type t = B909 | A909 of int | C909 of int end
let () = M909_0.(go [A909 5; B909 5; C909] (function A909 n -> n + 0 | B909 n -> n + 1 | C909 -> 2) [A909 1, A909 2; A909 1, B909 2; A909 1, C909; B909 1, A909 2; B909 1, B909 2; B909 1, C909; C909, A909 2; C909, B909 2; C909, C909])
let () = M909_1.(go [B909; A909 5; C909 5] (function B909 -> 0 | A909 n -> n + 1 | C909 n -> n + 2) [B909, B909; B909, A909 2; B909, C909 2; A909 1, B909; A909 1, A909 2; A909 1, C909 2; C909 1, B909; C909 1, A909 2; C909 1, C909 2])
let () = print_newline ()

module M910_0 = struct type t = A910 of int | B910 of int | C910 end
module M910_1 = struct type t = B910 of int | A910 | C910 end
let () = M910_0.(go [A910 5; B910 5; C910] (function A910 n -> n + 0 | B910 n -> n + 1 | C910 -> 2) [A910 1, A910 2; A910 1, B910 2; A910 1, C910; B910 1, A910 2; B910 1, B910 2; B910 1, C910; C910, A910 2; C910, B910 2; C910, C910])
let () = M910_1.(go [B910 5; A910; C910] (function B910 n -> n + 0 | A910 -> 1 | C910 -> 2) [B910 1, B910 2; B910 1, A910; B910 1, C910; A910, B910 2; A910, A910; A910, C910; C910, B910 2; C910, A910; C910, C910])
let () = print_newline ()

module M911_0 = struct type t = A911 of int | B911 of int | C911 end
module M911_1 = struct type t = B911 of int | A911 | C911 of int end
let () = M911_0.(go [A911 5; B911 5; C911] (function A911 n -> n + 0 | B911 n -> n + 1 | C911 -> 2) [A911 1, A911 2; A911 1, B911 2; A911 1, C911; B911 1, A911 2; B911 1, B911 2; B911 1, C911; C911, A911 2; C911, B911 2; C911, C911])
let () = M911_1.(go [B911 5; A911; C911 5] (function B911 n -> n + 0 | A911 -> 1 | C911 n -> n + 2) [B911 1, B911 2; B911 1, A911; B911 1, C911 2; A911, B911 2; A911, A911; A911, C911 2; C911 1, B911 2; C911 1, A911; C911 1, C911 2])
let () = print_newline ()

module M912_0 = struct type t = A912 of int | B912 of int | C912 end
module M912_1 = struct type t = B912 of int | A912 of int | C912 end
let () = M912_0.(go [A912 5; B912 5; C912] (function A912 n -> n + 0 | B912 n -> n + 1 | C912 -> 2) [A912 1, A912 2; A912 1, C912; B912 1, B912 2; B912 1, C912; C912, A912 2; C912, B912 2; C912, C912])
let () = M912_1.(go [B912 5; A912 5; C912] (function B912 n -> n + 0 | A912 n -> n + 1 | C912 -> 2) [B912 1, B912 2; B912 1, C912; A912 1, A912 2; A912 1, C912; C912, B912 2; C912, A912 2; C912, C912])
let () = print_newline ()

module M913_0 = struct type t = A913 of int | B913 of int | C913 end
module M913_1 = struct type t = B913 of int | A913 of int | C913 of int end
let () = M913_0.(go [A913 5; B913 5; C913] (function A913 n -> n + 0 | B913 n -> n + 1 | C913 -> 2) [A913 1, A913 2; A913 1, C913; B913 1, B913 2; B913 1, C913; C913, A913 2; C913, B913 2; C913, C913])
let () = M913_1.(go [B913 5; A913 5; C913 5] (function B913 n -> n + 0 | A913 n -> n + 1 | C913 n -> n + 2) [B913 1, B913 2; B913 1, C913 2; A913 1, A913 2; A913 1, C913 2; C913 1, B913 2; C913 1, A913 2; C913 1, C913 2])
let () = print_newline ()

module M914_0 = struct type t = A914 of int | B914 of int | C914 end
module M914_1 = struct type t = B914 | C914 | A914 end
let () = M914_0.(go [A914 5; B914 5; C914] (function A914 n -> n + 0 | B914 n -> n + 1 | C914 -> 2) [A914 1, A914 2; A914 1, B914 2; A914 1, C914; B914 1, A914 2; B914 1, B914 2; B914 1, C914; C914, A914 2; C914, B914 2; C914, C914])
let () = M914_1.(go [B914; C914; A914] (function B914 -> 0 | C914 -> 1 | A914 -> 2) [B914, B914; B914, C914; B914, A914; C914, B914; C914, C914; C914, A914; A914, B914; A914, C914; A914, A914])
let () = print_newline ()

module M915_0 = struct type t = A915 of int | B915 of int | C915 end
module M915_1 = struct type t = B915 | C915 | A915 of int end
let () = M915_0.(go [A915 5; B915 5; C915] (function A915 n -> n + 0 | B915 n -> n + 1 | C915 -> 2) [A915 1, A915 2; A915 1, B915 2; A915 1, C915; B915 1, A915 2; B915 1, B915 2; B915 1, C915; C915, A915 2; C915, B915 2; C915, C915])
let () = M915_1.(go [B915; C915; A915 5] (function B915 -> 0 | C915 -> 1 | A915 n -> n + 2) [B915, B915; B915, C915; B915, A915 2; C915, B915; C915, C915; C915, A915 2; A915 1, B915; A915 1, C915; A915 1, A915 2])
let () = print_newline ()

module M916_0 = struct type t = A916 of int | B916 of int | C916 end
module M916_1 = struct type t = B916 | C916 of int | A916 end
let () = M916_0.(go [A916 5; B916 5; C916] (function A916 n -> n + 0 | B916 n -> n + 1 | C916 -> 2) [A916 1, A916 2; A916 1, B916 2; A916 1, C916; B916 1, A916 2; B916 1, B916 2; B916 1, C916; C916, A916 2; C916, B916 2; C916, C916])
let () = M916_1.(go [B916; C916 5; A916] (function B916 -> 0 | C916 n -> n + 1 | A916 -> 2) [B916, B916; B916, C916 2; B916, A916; C916 1, B916; C916 1, C916 2; C916 1, A916; A916, B916; A916, C916 2; A916, A916])
let () = print_newline ()

module M917_0 = struct type t = A917 of int | B917 of int | C917 end
module M917_1 = struct type t = B917 | C917 of int | A917 of int end
let () = M917_0.(go [A917 5; B917 5; C917] (function A917 n -> n + 0 | B917 n -> n + 1 | C917 -> 2) [A917 1, A917 2; A917 1, B917 2; A917 1, C917; B917 1, A917 2; B917 1, B917 2; B917 1, C917; C917, A917 2; C917, B917 2; C917, C917])
let () = M917_1.(go [B917; C917 5; A917 5] (function B917 -> 0 | C917 n -> n + 1 | A917 n -> n + 2) [B917, B917; B917, C917 2; B917, A917 2; C917 1, B917; C917 1, C917 2; C917 1, A917 2; A917 1, B917; A917 1, C917 2; A917 1, A917 2])
let () = print_newline ()

module M918_0 = struct type t = A918 of int | B918 of int | C918 end
module M918_1 = struct type t = B918 of int | C918 | A918 end
let () = M918_0.(go [A918 5; B918 5; C918] (function A918 n -> n + 0 | B918 n -> n + 1 | C918 -> 2) [A918 1, A918 2; A918 1, B918 2; A918 1, C918; B918 1, A918 2; B918 1, B918 2; B918 1, C918; C918, A918 2; C918, B918 2; C918, C918])
let () = M918_1.(go [B918 5; C918; A918] (function B918 n -> n + 0 | C918 -> 1 | A918 -> 2) [B918 1, B918 2; B918 1, C918; B918 1, A918; C918, B918 2; C918, C918; C918, A918; A918, B918 2; A918, C918; A918, A918])
let () = print_newline ()

module M919_0 = struct type t = A919 of int | B919 of int | C919 end
module M919_1 = struct type t = B919 of int | C919 | A919 of int end
let () = M919_0.(go [A919 5; B919 5; C919] (function A919 n -> n + 0 | B919 n -> n + 1 | C919 -> 2) [A919 1, A919 2; A919 1, C919; B919 1, B919 2; B919 1, C919; C919, A919 2; C919, B919 2; C919, C919])
let () = M919_1.(go [B919 5; C919; A919 5] (function B919 n -> n + 0 | C919 -> 1 | A919 n -> n + 2) [B919 1, B919 2; B919 1, C919; C919, B919 2; C919, C919; C919, A919 2; A919 1, C919; A919 1, A919 2])
let () = print_newline ()

module M920_0 = struct type t = A920 of int | B920 of int | C920 end
module M920_1 = struct type t = B920 of int | C920 of int | A920 end
let () = M920_0.(go [A920 5; B920 5; C920] (function A920 n -> n + 0 | B920 n -> n + 1 | C920 -> 2) [A920 1, A920 2; A920 1, B920 2; A920 1, C920; B920 1, A920 2; B920 1, B920 2; B920 1, C920; C920, A920 2; C920, B920 2; C920, C920])
let () = M920_1.(go [B920 5; C920 5; A920] (function B920 n -> n + 0 | C920 n -> n + 1 | A920 -> 2) [B920 1, B920 2; B920 1, C920 2; B920 1, A920; C920 1, B920 2; C920 1, C920 2; C920 1, A920; A920, B920 2; A920, C920 2; A920, A920])
let () = print_newline ()

module M921_0 = struct type t = A921 of int | B921 of int | C921 end
module M921_1 = struct type t = B921 of int | C921 of int | A921 of int end
let () = M921_0.(go [A921 5; B921 5; C921] (function A921 n -> n + 0 | B921 n -> n + 1 | C921 -> 2) [A921 1, A921 2; A921 1, C921; B921 1, B921 2; B921 1, C921; C921, A921 2; C921, B921 2; C921, C921])
let () = M921_1.(go [B921 5; C921 5; A921 5] (function B921 n -> n + 0 | C921 n -> n + 1 | A921 n -> n + 2) [B921 1, B921 2; B921 1, C921 2; C921 1, B921 2; C921 1, C921 2; C921 1, A921 2; A921 1, C921 2; A921 1, A921 2])
let () = print_newline ()

module M922_0 = struct type t = A922 of int | B922 of int | C922 end
module M922_1 = struct type t = C922 | A922 | B922 end
let () = M922_0.(go [A922 5; B922 5; C922] (function A922 n -> n + 0 | B922 n -> n + 1 | C922 -> 2) [A922 1, A922 2; A922 1, B922 2; A922 1, C922; B922 1, A922 2; B922 1, B922 2; B922 1, C922; C922, A922 2; C922, B922 2; C922, C922])
let () = M922_1.(go [C922; A922; B922] (function C922 -> 0 | A922 -> 1 | B922 -> 2) [C922, C922; C922, A922; C922, B922; A922, C922; A922, A922; A922, B922; B922, C922; B922, A922; B922, B922])
let () = print_newline ()

module M923_0 = struct type t = A923 of int | B923 of int | C923 end
module M923_1 = struct type t = C923 | A923 | B923 of int end
let () = M923_0.(go [A923 5; B923 5; C923] (function A923 n -> n + 0 | B923 n -> n + 1 | C923 -> 2) [A923 1, A923 2; A923 1, B923 2; A923 1, C923; B923 1, A923 2; B923 1, B923 2; B923 1, C923; C923, A923 2; C923, B923 2; C923, C923])
let () = M923_1.(go [C923; A923; B923 5] (function C923 -> 0 | A923 -> 1 | B923 n -> n + 2) [C923, C923; C923, A923; C923, B923 2; A923, C923; A923, A923; A923, B923 2; B923 1, C923; B923 1, A923; B923 1, B923 2])
let () = print_newline ()

module M924_0 = struct type t = A924 of int | B924 of int | C924 end
module M924_1 = struct type t = C924 | A924 of int | B924 end
let () = M924_0.(go [A924 5; B924 5; C924] (function A924 n -> n + 0 | B924 n -> n + 1 | C924 -> 2) [A924 1, A924 2; A924 1, B924 2; A924 1, C924; B924 1, A924 2; B924 1, B924 2; B924 1, C924; C924, A924 2; C924, B924 2; C924, C924])
let () = M924_1.(go [C924; A924 5; B924] (function C924 -> 0 | A924 n -> n + 1 | B924 -> 2) [C924, C924; C924, A924 2; C924, B924; A924 1, C924; A924 1, A924 2; A924 1, B924; B924, C924; B924, A924 2; B924, B924])
let () = print_newline ()

module M925_0 = struct type t = A925 of int | B925 of int | C925 end
module M925_1 = struct type t = C925 | A925 of int | B925 of int end
let () = M925_0.(go [A925 5; B925 5; C925] (function A925 n -> n + 0 | B925 n -> n + 1 | C925 -> 2) [A925 1, A925 2; A925 1, B925 2; A925 1, C925; B925 1, A925 2; B925 1, B925 2; B925 1, C925; C925, A925 2; C925, B925 2; C925, C925])
let () = M925_1.(go [C925; A925 5; B925 5] (function C925 -> 0 | A925 n -> n + 1 | B925 n -> n + 2) [C925, C925; C925, A925 2; C925, B925 2; A925 1, C925; A925 1, A925 2; A925 1, B925 2; B925 1, C925; B925 1, A925 2; B925 1, B925 2])
let () = print_newline ()

module M926_0 = struct type t = A926 of int | B926 of int | C926 end
module M926_1 = struct type t = C926 of int | A926 | B926 end
let () = M926_0.(go [A926 5; B926 5; C926] (function A926 n -> n + 0 | B926 n -> n + 1 | C926 -> 2) [A926 1, A926 2; A926 1, B926 2; A926 1, C926; B926 1, A926 2; B926 1, B926 2; B926 1, C926; C926, A926 2; C926, B926 2; C926, C926])
let () = M926_1.(go [C926 5; A926; B926] (function C926 n -> n + 0 | A926 -> 1 | B926 -> 2) [C926 1, C926 2; C926 1, A926; C926 1, B926; A926, C926 2; A926, A926; A926, B926; B926, C926 2; B926, A926; B926, B926])
let () = print_newline ()

module M927_0 = struct type t = A927 of int | B927 of int | C927 end
module M927_1 = struct type t = C927 of int | A927 | B927 of int end
let () = M927_0.(go [A927 5; B927 5; C927] (function A927 n -> n + 0 | B927 n -> n + 1 | C927 -> 2) [A927 1, A927 2; A927 1, B927 2; A927 1, C927; B927 1, A927 2; B927 1, B927 2; B927 1, C927; C927, A927 2; C927, B927 2; C927, C927])
let () = M927_1.(go [C927 5; A927; B927 5] (function C927 n -> n + 0 | A927 -> 1 | B927 n -> n + 2) [C927 1, C927 2; C927 1, A927; C927 1, B927 2; A927, C927 2; A927, A927; A927, B927 2; B927 1, C927 2; B927 1, A927; B927 1, B927 2])
let () = print_newline ()

module M928_0 = struct type t = A928 of int | B928 of int | C928 end
module M928_1 = struct type t = C928 of int | A928 of int | B928 end
let () = M928_0.(go [A928 5; B928 5; C928] (function A928 n -> n + 0 | B928 n -> n + 1 | C928 -> 2) [A928 1, A928 2; A928 1, B928 2; A928 1, C928; B928 1, A928 2; B928 1, B928 2; B928 1, C928; C928, A928 2; C928, B928 2; C928, C928])
let () = M928_1.(go [C928 5; A928 5; B928] (function C928 n -> n + 0 | A928 n -> n + 1 | B928 -> 2) [C928 1, C928 2; C928 1, A928 2; C928 1, B928; A928 1, C928 2; A928 1, A928 2; A928 1, B928; B928, C928 2; B928, A928 2; B928, B928])
let () = print_newline ()

module M929_0 = struct type t = A929 of int | B929 of int | C929 end
module M929_1 = struct type t = C929 of int | A929 of int | B929 of int end
let () = M929_0.(go [A929 5; B929 5; C929] (function A929 n -> n + 0 | B929 n -> n + 1 | C929 -> 2) [A929 1, A929 2; A929 1, B929 2; A929 1, C929; B929 1, A929 2; B929 1, B929 2; B929 1, C929; C929, A929 2; C929, B929 2; C929, C929])
let () = M929_1.(go [C929 5; A929 5; B929 5] (function C929 n -> n + 0 | A929 n -> n + 1 | B929 n -> n + 2) [C929 1, C929 2; C929 1, A929 2; C929 1, B929 2; A929 1, C929 2; A929 1, A929 2; A929 1, B929 2; B929 1, C929 2; B929 1, A929 2; B929 1, B929 2])
let () = print_newline ()

module M930_0 = struct type t = A930 of int | B930 of int | C930 end
module M930_1 = struct type t = C930 | B930 | A930 end
let () = M930_0.(go [A930 5; B930 5; C930] (function A930 n -> n + 0 | B930 n -> n + 1 | C930 -> 2) [A930 1, A930 2; A930 1, B930 2; A930 1, C930; B930 1, A930 2; B930 1, B930 2; B930 1, C930; C930, A930 2; C930, B930 2; C930, C930])
let () = M930_1.(go [C930; B930; A930] (function C930 -> 0 | B930 -> 1 | A930 -> 2) [C930, C930; C930, B930; C930, A930; B930, C930; B930, B930; B930, A930; A930, C930; A930, B930; A930, A930])
let () = print_newline ()

module M931_0 = struct type t = A931 of int | B931 of int | C931 end
module M931_1 = struct type t = C931 | B931 | A931 of int end
let () = M931_0.(go [A931 5; B931 5; C931] (function A931 n -> n + 0 | B931 n -> n + 1 | C931 -> 2) [A931 1, A931 2; A931 1, B931 2; A931 1, C931; B931 1, A931 2; B931 1, B931 2; B931 1, C931; C931, A931 2; C931, B931 2; C931, C931])
let () = M931_1.(go [C931; B931; A931 5] (function C931 -> 0 | B931 -> 1 | A931 n -> n + 2) [C931, C931; C931, B931; C931, A931 2; B931, C931; B931, B931; B931, A931 2; A931 1, C931; A931 1, B931; A931 1, A931 2])
let () = print_newline ()

module M932_0 = struct type t = A932 of int | B932 of int | C932 end
module M932_1 = struct type t = C932 | B932 of int | A932 end
let () = M932_0.(go [A932 5; B932 5; C932] (function A932 n -> n + 0 | B932 n -> n + 1 | C932 -> 2) [A932 1, A932 2; A932 1, B932 2; A932 1, C932; B932 1, A932 2; B932 1, B932 2; B932 1, C932; C932, A932 2; C932, B932 2; C932, C932])
let () = M932_1.(go [C932; B932 5; A932] (function C932 -> 0 | B932 n -> n + 1 | A932 -> 2) [C932, C932; C932, B932 2; C932, A932; B932 1, C932; B932 1, B932 2; B932 1, A932; A932, C932; A932, B932 2; A932, A932])
let () = print_newline ()

module M933_0 = struct type t = A933 of int | B933 of int | C933 end
module M933_1 = struct type t = C933 | B933 of int | A933 of int end
let () = M933_0.(go [A933 5; B933 5; C933] (function A933 n -> n + 0 | B933 n -> n + 1 | C933 -> 2) [A933 1, A933 2; A933 1, C933; B933 1, B933 2; B933 1, C933; C933, A933 2; C933, B933 2; C933, C933])
let () = M933_1.(go [C933; B933 5; A933 5] (function C933 -> 0 | B933 n -> n + 1 | A933 n -> n + 2) [C933, C933; C933, B933 2; C933, A933 2; B933 1, C933; B933 1, B933 2; A933 1, C933; A933 1, A933 2])
let () = print_newline ()

module M934_0 = struct type t = A934 of int | B934 of int | C934 end
module M934_1 = struct type t = C934 of int | B934 | A934 end
let () = M934_0.(go [A934 5; B934 5; C934] (function A934 n -> n + 0 | B934 n -> n + 1 | C934 -> 2) [A934 1, A934 2; A934 1, B934 2; A934 1, C934; B934 1, A934 2; B934 1, B934 2; B934 1, C934; C934, A934 2; C934, B934 2; C934, C934])
let () = M934_1.(go [C934 5; B934; A934] (function C934 n -> n + 0 | B934 -> 1 | A934 -> 2) [C934 1, C934 2; C934 1, B934; C934 1, A934; B934, C934 2; B934, B934; B934, A934; A934, C934 2; A934, B934; A934, A934])
let () = print_newline ()

module M935_0 = struct type t = A935 of int | B935 of int | C935 end
module M935_1 = struct type t = C935 of int | B935 | A935 of int end
let () = M935_0.(go [A935 5; B935 5; C935] (function A935 n -> n + 0 | B935 n -> n + 1 | C935 -> 2) [A935 1, A935 2; A935 1, B935 2; A935 1, C935; B935 1, A935 2; B935 1, B935 2; B935 1, C935; C935, A935 2; C935, B935 2; C935, C935])
let () = M935_1.(go [C935 5; B935; A935 5] (function C935 n -> n + 0 | B935 -> 1 | A935 n -> n + 2) [C935 1, C935 2; C935 1, B935; C935 1, A935 2; B935, C935 2; B935, B935; B935, A935 2; A935 1, C935 2; A935 1, B935; A935 1, A935 2])
let () = print_newline ()

module M936_0 = struct type t = A936 of int | B936 of int | C936 end
module M936_1 = struct type t = C936 of int | B936 of int | A936 end
let () = M936_0.(go [A936 5; B936 5; C936] (function A936 n -> n + 0 | B936 n -> n + 1 | C936 -> 2) [A936 1, A936 2; A936 1, B936 2; A936 1, C936; B936 1, A936 2; B936 1, B936 2; B936 1, C936; C936, A936 2; C936, B936 2; C936, C936])
let () = M936_1.(go [C936 5; B936 5; A936] (function C936 n -> n + 0 | B936 n -> n + 1 | A936 -> 2) [C936 1, C936 2; C936 1, B936 2; C936 1, A936; B936 1, C936 2; B936 1, B936 2; B936 1, A936; A936, C936 2; A936, B936 2; A936, A936])
let () = print_newline ()

module M937_0 = struct type t = A937 of int | B937 of int | C937 end
module M937_1 = struct type t = C937 of int | B937 of int | A937 of int end
let () = M937_0.(go [A937 5; B937 5; C937] (function A937 n -> n + 0 | B937 n -> n + 1 | C937 -> 2) [A937 1, A937 2; A937 1, C937; B937 1, B937 2; B937 1, C937; C937, A937 2; C937, B937 2; C937, C937])
let () = M937_1.(go [C937 5; B937 5; A937 5] (function C937 n -> n + 0 | B937 n -> n + 1 | A937 n -> n + 2) [C937 1, C937 2; C937 1, B937 2; C937 1, A937 2; B937 1, C937 2; B937 1, B937 2; A937 1, C937 2; A937 1, A937 2])
let () = print_newline ()

module M938_0 = struct type t = A938 of int | B938 of int | C938 of int end
module M938_1 = struct type t = A938 end
let () = M938_0.(go [A938 5; B938 5; C938 5] (function A938 n -> n + 0 | B938 n -> n + 1 | C938 n -> n + 2) [A938 1, A938 2; A938 1, B938 2; A938 1, C938 2; B938 1, A938 2; B938 1, B938 2; B938 1, C938 2; C938 1, A938 2; C938 1, B938 2; C938 1, C938 2])
let () = M938_1.(go [A938] (function A938 -> 0) [A938, A938])
let () = print_newline ()

module M939_0 = struct type t = A939 of int | B939 of int | C939 of int end
module M939_1 = struct type t = A939 of int end
let () = M939_0.(go [A939 5; B939 5; C939 5] (function A939 n -> n + 0 | B939 n -> n + 1 | C939 n -> n + 2) [A939 1, A939 2; A939 1, B939 2; A939 1, C939 2; B939 1, A939 2; B939 1, B939 2; B939 1, C939 2; C939 1, A939 2; C939 1, B939 2; C939 1, C939 2])
let () = M939_1.(go [A939 5] (function A939 n -> n + 0) [A939 1, A939 2])
let () = print_newline ()

module M940_0 = struct type t = A940 of int | B940 of int | C940 of int end
module M940_1 = struct type t = B940 end
let () = M940_0.(go [A940 5; B940 5; C940 5] (function A940 n -> n + 0 | B940 n -> n + 1 | C940 n -> n + 2) [A940 1, A940 2; A940 1, B940 2; A940 1, C940 2; B940 1, A940 2; B940 1, B940 2; B940 1, C940 2; C940 1, A940 2; C940 1, B940 2; C940 1, C940 2])
let () = M940_1.(go [B940] (function B940 -> 0) [B940, B940])
let () = print_newline ()

module M941_0 = struct type t = A941 of int | B941 of int | C941 of int end
module M941_1 = struct type t = B941 of int end
let () = M941_0.(go [A941 5; B941 5; C941 5] (function A941 n -> n + 0 | B941 n -> n + 1 | C941 n -> n + 2) [A941 1, A941 2; A941 1, B941 2; A941 1, C941 2; B941 1, A941 2; B941 1, B941 2; B941 1, C941 2; C941 1, A941 2; C941 1, B941 2; C941 1, C941 2])
let () = M941_1.(go [B941 5] (function B941 n -> n + 0) [B941 1, B941 2])
let () = print_newline ()

module M942_0 = struct type t = A942 of int | B942 of int | C942 of int end
module M942_1 = struct type t = C942 end
let () = M942_0.(go [A942 5; B942 5; C942 5] (function A942 n -> n + 0 | B942 n -> n + 1 | C942 n -> n + 2) [A942 1, A942 2; A942 1, B942 2; A942 1, C942 2; B942 1, A942 2; B942 1, B942 2; B942 1, C942 2; C942 1, A942 2; C942 1, B942 2; C942 1, C942 2])
let () = M942_1.(go [C942] (function C942 -> 0) [C942, C942])
let () = print_newline ()

module M943_0 = struct type t = A943 of int | B943 of int | C943 of int end
module M943_1 = struct type t = C943 of int end
let () = M943_0.(go [A943 5; B943 5; C943 5] (function A943 n -> n + 0 | B943 n -> n + 1 | C943 n -> n + 2) [A943 1, A943 2; A943 1, B943 2; A943 1, C943 2; B943 1, A943 2; B943 1, B943 2; B943 1, C943 2; C943 1, A943 2; C943 1, B943 2; C943 1, C943 2])
let () = M943_1.(go [C943 5] (function C943 n -> n + 0) [C943 1, C943 2])
let () = print_newline ()

module M944_0 = struct type t = A944 of int | B944 of int | C944 of int end
module M944_1 = struct type t = A944 | B944 end
let () = M944_0.(go [A944 5; B944 5; C944 5] (function A944 n -> n + 0 | B944 n -> n + 1 | C944 n -> n + 2) [A944 1, A944 2; A944 1, B944 2; A944 1, C944 2; B944 1, A944 2; B944 1, B944 2; B944 1, C944 2; C944 1, A944 2; C944 1, B944 2; C944 1, C944 2])
let () = M944_1.(go [A944; B944] (function A944 -> 0 | B944 -> 1) [A944, A944; A944, B944; B944, A944; B944, B944])
let () = print_newline ()

module M945_0 = struct type t = A945 of int | B945 of int | C945 of int end
module M945_1 = struct type t = A945 | B945 of int end
let () = M945_0.(go [A945 5; B945 5; C945 5] (function A945 n -> n + 0 | B945 n -> n + 1 | C945 n -> n + 2) [A945 1, A945 2; A945 1, B945 2; A945 1, C945 2; B945 1, A945 2; B945 1, B945 2; B945 1, C945 2; C945 1, A945 2; C945 1, B945 2; C945 1, C945 2])
let () = M945_1.(go [A945; B945 5] (function A945 -> 0 | B945 n -> n + 1) [A945, A945; A945, B945 2; B945 1, A945; B945 1, B945 2])
let () = print_newline ()

module M946_0 = struct type t = A946 of int | B946 of int | C946 of int end
module M946_1 = struct type t = A946 of int | B946 end
let () = M946_0.(go [A946 5; B946 5; C946 5] (function A946 n -> n + 0 | B946 n -> n + 1 | C946 n -> n + 2) [A946 1, A946 2; A946 1, B946 2; A946 1, C946 2; B946 1, A946 2; B946 1, B946 2; B946 1, C946 2; C946 1, A946 2; C946 1, B946 2; C946 1, C946 2])
let () = M946_1.(go [A946 5; B946] (function A946 n -> n + 0 | B946 -> 1) [A946 1, A946 2; A946 1, B946; B946, A946 2; B946, B946])
let () = print_newline ()

module M947_0 = struct type t = A947 of int | B947 of int | C947 of int end
module M947_1 = struct type t = A947 of int | B947 of int end
let () = M947_0.(go [A947 5; B947 5; C947 5] (function A947 n -> n + 0 | B947 n -> n + 1 | C947 n -> n + 2) [A947 1, A947 2; A947 1, B947 2; A947 1, C947 2; B947 1, A947 2; B947 1, B947 2; B947 1, C947 2; C947 1, A947 2; C947 1, B947 2; C947 1, C947 2])
let () = M947_1.(go [A947 5; B947 5] (function A947 n -> n + 0 | B947 n -> n + 1) [A947 1, A947 2; A947 1, B947 2; B947 1, A947 2; B947 1, B947 2])
let () = print_newline ()

module M948_0 = struct type t = A948 of int | B948 of int | C948 of int end
module M948_1 = struct type t = A948 | C948 end
let () = M948_0.(go [A948 5; B948 5; C948 5] (function A948 n -> n + 0 | B948 n -> n + 1 | C948 n -> n + 2) [A948 1, A948 2; A948 1, B948 2; A948 1, C948 2; B948 1, A948 2; B948 1, B948 2; B948 1, C948 2; C948 1, A948 2; C948 1, B948 2; C948 1, C948 2])
let () = M948_1.(go [A948; C948] (function A948 -> 0 | C948 -> 1) [A948, A948; A948, C948; C948, A948; C948, C948])
let () = print_newline ()

module M949_0 = struct type t = A949 of int | B949 of int | C949 of int end
module M949_1 = struct type t = A949 | C949 of int end
let () = M949_0.(go [A949 5; B949 5; C949 5] (function A949 n -> n + 0 | B949 n -> n + 1 | C949 n -> n + 2) [A949 1, A949 2; A949 1, B949 2; A949 1, C949 2; B949 1, A949 2; B949 1, B949 2; B949 1, C949 2; C949 1, A949 2; C949 1, B949 2; C949 1, C949 2])
let () = M949_1.(go [A949; C949 5] (function A949 -> 0 | C949 n -> n + 1) [A949, A949; A949, C949 2; C949 1, A949; C949 1, C949 2])
let () = print_newline ()

module M950_0 = struct type t = A950 of int | B950 of int | C950 of int end
module M950_1 = struct type t = A950 of int | C950 end
let () = M950_0.(go [A950 5; B950 5; C950 5] (function A950 n -> n + 0 | B950 n -> n + 1 | C950 n -> n + 2) [A950 1, A950 2; A950 1, B950 2; A950 1, C950 2; B950 1, A950 2; B950 1, B950 2; B950 1, C950 2; C950 1, A950 2; C950 1, B950 2; C950 1, C950 2])
let () = M950_1.(go [A950 5; C950] (function A950 n -> n + 0 | C950 -> 1) [A950 1, A950 2; A950 1, C950; C950, A950 2; C950, C950])
let () = print_newline ()

module M951_0 = struct type t = A951 of int | B951 of int | C951 of int end
module M951_1 = struct type t = A951 of int | C951 of int end
let () = M951_0.(go [A951 5; B951 5; C951 5] (function A951 n -> n + 0 | B951 n -> n + 1 | C951 n -> n + 2) [A951 1, A951 2; A951 1, B951 2; A951 1, C951 2; B951 1, A951 2; B951 1, B951 2; B951 1, C951 2; C951 1, A951 2; C951 1, B951 2; C951 1, C951 2])
let () = M951_1.(go [A951 5; C951 5] (function A951 n -> n + 0 | C951 n -> n + 1) [A951 1, A951 2; A951 1, C951 2; C951 1, A951 2; C951 1, C951 2])
let () = print_newline ()

module M952_0 = struct type t = A952 of int | B952 of int | C952 of int end
module M952_1 = struct type t = B952 | A952 end
let () = M952_0.(go [A952 5; B952 5; C952 5] (function A952 n -> n + 0 | B952 n -> n + 1 | C952 n -> n + 2) [A952 1, A952 2; A952 1, B952 2; A952 1, C952 2; B952 1, A952 2; B952 1, B952 2; B952 1, C952 2; C952 1, A952 2; C952 1, B952 2; C952 1, C952 2])
let () = M952_1.(go [B952; A952] (function B952 -> 0 | A952 -> 1) [B952, B952; B952, A952; A952, B952; A952, A952])
let () = print_newline ()

module M953_0 = struct type t = A953 of int | B953 of int | C953 of int end
module M953_1 = struct type t = B953 | A953 of int end
let () = M953_0.(go [A953 5; B953 5; C953 5] (function A953 n -> n + 0 | B953 n -> n + 1 | C953 n -> n + 2) [A953 1, A953 2; A953 1, B953 2; A953 1, C953 2; B953 1, A953 2; B953 1, B953 2; B953 1, C953 2; C953 1, A953 2; C953 1, B953 2; C953 1, C953 2])
let () = M953_1.(go [B953; A953 5] (function B953 -> 0 | A953 n -> n + 1) [B953, B953; B953, A953 2; A953 1, B953; A953 1, A953 2])
let () = print_newline ()

module M954_0 = struct type t = A954 of int | B954 of int | C954 of int end
module M954_1 = struct type t = B954 of int | A954 end
let () = M954_0.(go [A954 5; B954 5; C954 5] (function A954 n -> n + 0 | B954 n -> n + 1 | C954 n -> n + 2) [A954 1, A954 2; A954 1, B954 2; A954 1, C954 2; B954 1, A954 2; B954 1, B954 2; B954 1, C954 2; C954 1, A954 2; C954 1, B954 2; C954 1, C954 2])
let () = M954_1.(go [B954 5; A954] (function B954 n -> n + 0 | A954 -> 1) [B954 1, B954 2; B954 1, A954; A954, B954 2; A954, A954])
let () = print_newline ()

module M955_0 = struct type t = A955 of int | B955 of int | C955 of int end
module M955_1 = struct type t = B955 of int | A955 of int end
let () = M955_0.(go [A955 5; B955 5; C955 5] (function A955 n -> n + 0 | B955 n -> n + 1 | C955 n -> n + 2) [A955 1, A955 2; A955 1, C955 2; B955 1, B955 2; B955 1, C955 2; C955 1, A955 2; C955 1, B955 2; C955 1, C955 2])
let () = M955_1.(go [B955 5; A955 5] (function B955 n -> n + 0 | A955 n -> n + 1) [B955 1, B955 2; A955 1, A955 2])
let () = print_newline ()

module M956_0 = struct type t = A956 of int | B956 of int | C956 of int end
module M956_1 = struct type t = B956 | C956 end
let () = M956_0.(go [A956 5; B956 5; C956 5] (function A956 n -> n + 0 | B956 n -> n + 1 | C956 n -> n + 2) [A956 1, A956 2; A956 1, B956 2; A956 1, C956 2; B956 1, A956 2; B956 1, B956 2; B956 1, C956 2; C956 1, A956 2; C956 1, B956 2; C956 1, C956 2])
let () = M956_1.(go [B956; C956] (function B956 -> 0 | C956 -> 1) [B956, B956; B956, C956; C956, B956; C956, C956])
let () = print_newline ()

module M957_0 = struct type t = A957 of int | B957 of int | C957 of int end
module M957_1 = struct type t = B957 | C957 of int end
let () = M957_0.(go [A957 5; B957 5; C957 5] (function A957 n -> n + 0 | B957 n -> n + 1 | C957 n -> n + 2) [A957 1, A957 2; A957 1, B957 2; A957 1, C957 2; B957 1, A957 2; B957 1, B957 2; B957 1, C957 2; C957 1, A957 2; C957 1, B957 2; C957 1, C957 2])
let () = M957_1.(go [B957; C957 5] (function B957 -> 0 | C957 n -> n + 1) [B957, B957; B957, C957 2; C957 1, B957; C957 1, C957 2])
let () = print_newline ()

module M958_0 = struct type t = A958 of int | B958 of int | C958 of int end
module M958_1 = struct type t = B958 of int | C958 end
let () = M958_0.(go [A958 5; B958 5; C958 5] (function A958 n -> n + 0 | B958 n -> n + 1 | C958 n -> n + 2) [A958 1, A958 2; A958 1, B958 2; A958 1, C958 2; B958 1, A958 2; B958 1, B958 2; B958 1, C958 2; C958 1, A958 2; C958 1, B958 2; C958 1, C958 2])
let () = M958_1.(go [B958 5; C958] (function B958 n -> n + 0 | C958 -> 1) [B958 1, B958 2; B958 1, C958; C958, B958 2; C958, C958])
let () = print_newline ()

module M959_0 = struct type t = A959 of int | B959 of int | C959 of int end
module M959_1 = struct type t = B959 of int | C959 of int end
let () = M959_0.(go [A959 5; B959 5; C959 5] (function A959 n -> n + 0 | B959 n -> n + 1 | C959 n -> n + 2) [A959 1, A959 2; A959 1, B959 2; A959 1, C959 2; B959 1, A959 2; B959 1, B959 2; B959 1, C959 2; C959 1, A959 2; C959 1, B959 2; C959 1, C959 2])
let () = M959_1.(go [B959 5; C959 5] (function B959 n -> n + 0 | C959 n -> n + 1) [B959 1, B959 2; B959 1, C959 2; C959 1, B959 2; C959 1, C959 2])
let () = print_newline ()

module M960_0 = struct type t = A960 of int | B960 of int | C960 of int end
module M960_1 = struct type t = C960 | A960 end
let () = M960_0.(go [A960 5; B960 5; C960 5] (function A960 n -> n + 0 | B960 n -> n + 1 | C960 n -> n + 2) [A960 1, A960 2; A960 1, B960 2; A960 1, C960 2; B960 1, A960 2; B960 1, B960 2; B960 1, C960 2; C960 1, A960 2; C960 1, B960 2; C960 1, C960 2])
let () = M960_1.(go [C960; A960] (function C960 -> 0 | A960 -> 1) [C960, C960; C960, A960; A960, C960; A960, A960])
let () = print_newline ()

module M961_0 = struct type t = A961 of int | B961 of int | C961 of int end
module M961_1 = struct type t = C961 | A961 of int end
let () = M961_0.(go [A961 5; B961 5; C961 5] (function A961 n -> n + 0 | B961 n -> n + 1 | C961 n -> n + 2) [A961 1, A961 2; A961 1, B961 2; A961 1, C961 2; B961 1, A961 2; B961 1, B961 2; B961 1, C961 2; C961 1, A961 2; C961 1, B961 2; C961 1, C961 2])
let () = M961_1.(go [C961; A961 5] (function C961 -> 0 | A961 n -> n + 1) [C961, C961; C961, A961 2; A961 1, C961; A961 1, A961 2])
let () = print_newline ()

module M962_0 = struct type t = A962 of int | B962 of int | C962 of int end
module M962_1 = struct type t = C962 of int | A962 end
let () = M962_0.(go [A962 5; B962 5; C962 5] (function A962 n -> n + 0 | B962 n -> n + 1 | C962 n -> n + 2) [A962 1, A962 2; A962 1, B962 2; A962 1, C962 2; B962 1, A962 2; B962 1, B962 2; B962 1, C962 2; C962 1, A962 2; C962 1, B962 2; C962 1, C962 2])
let () = M962_1.(go [C962 5; A962] (function C962 n -> n + 0 | A962 -> 1) [C962 1, C962 2; C962 1, A962; A962, C962 2; A962, A962])
let () = print_newline ()

module M963_0 = struct type t = A963 of int | B963 of int | C963 of int end
module M963_1 = struct type t = C963 of int | A963 of int end
let () = M963_0.(go [A963 5; B963 5; C963 5] (function A963 n -> n + 0 | B963 n -> n + 1 | C963 n -> n + 2) [A963 1, A963 2; A963 1, B963 2; B963 1, A963 2; B963 1, B963 2; B963 1, C963 2; C963 1, B963 2; C963 1, C963 2])
let () = M963_1.(go [C963 5; A963 5] (function C963 n -> n + 0 | A963 n -> n + 1) [C963 1, C963 2; A963 1, A963 2])
let () = print_newline ()

module M964_0 = struct type t = A964 of int | B964 of int | C964 of int end
module M964_1 = struct type t = C964 | B964 end
let () = M964_0.(go [A964 5; B964 5; C964 5] (function A964 n -> n + 0 | B964 n -> n + 1 | C964 n -> n + 2) [A964 1, A964 2; A964 1, B964 2; A964 1, C964 2; B964 1, A964 2; B964 1, B964 2; B964 1, C964 2; C964 1, A964 2; C964 1, B964 2; C964 1, C964 2])
let () = M964_1.(go [C964; B964] (function C964 -> 0 | B964 -> 1) [C964, C964; C964, B964; B964, C964; B964, B964])
let () = print_newline ()

module M965_0 = struct type t = A965 of int | B965 of int | C965 of int end
module M965_1 = struct type t = C965 | B965 of int end
let () = M965_0.(go [A965 5; B965 5; C965 5] (function A965 n -> n + 0 | B965 n -> n + 1 | C965 n -> n + 2) [A965 1, A965 2; A965 1, B965 2; A965 1, C965 2; B965 1, A965 2; B965 1, B965 2; B965 1, C965 2; C965 1, A965 2; C965 1, B965 2; C965 1, C965 2])
let () = M965_1.(go [C965; B965 5] (function C965 -> 0 | B965 n -> n + 1) [C965, C965; C965, B965 2; B965 1, C965; B965 1, B965 2])
let () = print_newline ()

module M966_0 = struct type t = A966 of int | B966 of int | C966 of int end
module M966_1 = struct type t = C966 of int | B966 end
let () = M966_0.(go [A966 5; B966 5; C966 5] (function A966 n -> n + 0 | B966 n -> n + 1 | C966 n -> n + 2) [A966 1, A966 2; A966 1, B966 2; A966 1, C966 2; B966 1, A966 2; B966 1, B966 2; B966 1, C966 2; C966 1, A966 2; C966 1, B966 2; C966 1, C966 2])
let () = M966_1.(go [C966 5; B966] (function C966 n -> n + 0 | B966 -> 1) [C966 1, C966 2; C966 1, B966; B966, C966 2; B966, B966])
let () = print_newline ()

module M967_0 = struct type t = A967 of int | B967 of int | C967 of int end
module M967_1 = struct type t = C967 of int | B967 of int end
let () = M967_0.(go [A967 5; B967 5; C967 5] (function A967 n -> n + 0 | B967 n -> n + 1 | C967 n -> n + 2) [A967 1, A967 2; A967 1, B967 2; A967 1, C967 2; B967 1, A967 2; B967 1, B967 2; C967 1, A967 2; C967 1, C967 2])
let () = M967_1.(go [C967 5; B967 5] (function C967 n -> n + 0 | B967 n -> n + 1) [C967 1, C967 2; B967 1, B967 2])
let () = print_newline ()

module M968_0 = struct type t = A968 of int | B968 of int | C968 of int end
module M968_1 = struct type t = A968 | B968 | C968 end
let () = M968_0.(go [A968 5; B968 5; C968 5] (function A968 n -> n + 0 | B968 n -> n + 1 | C968 n -> n + 2) [A968 1, A968 2; A968 1, B968 2; A968 1, C968 2; B968 1, A968 2; B968 1, B968 2; B968 1, C968 2; C968 1, A968 2; C968 1, B968 2; C968 1, C968 2])
let () = M968_1.(go [A968; B968; C968] (function A968 -> 0 | B968 -> 1 | C968 -> 2) [A968, A968; A968, B968; A968, C968; B968, A968; B968, B968; B968, C968; C968, A968; C968, B968; C968, C968])
let () = print_newline ()

module M969_0 = struct type t = A969 of int | B969 of int | C969 of int end
module M969_1 = struct type t = A969 | B969 | C969 of int end
let () = M969_0.(go [A969 5; B969 5; C969 5] (function A969 n -> n + 0 | B969 n -> n + 1 | C969 n -> n + 2) [A969 1, A969 2; A969 1, B969 2; A969 1, C969 2; B969 1, A969 2; B969 1, B969 2; B969 1, C969 2; C969 1, A969 2; C969 1, B969 2; C969 1, C969 2])
let () = M969_1.(go [A969; B969; C969 5] (function A969 -> 0 | B969 -> 1 | C969 n -> n + 2) [A969, A969; A969, B969; A969, C969 2; B969, A969; B969, B969; B969, C969 2; C969 1, A969; C969 1, B969; C969 1, C969 2])
let () = print_newline ()

module M970_0 = struct type t = A970 of int | B970 of int | C970 of int end
module M970_1 = struct type t = A970 | B970 of int | C970 end
let () = M970_0.(go [A970 5; B970 5; C970 5] (function A970 n -> n + 0 | B970 n -> n + 1 | C970 n -> n + 2) [A970 1, A970 2; A970 1, B970 2; A970 1, C970 2; B970 1, A970 2; B970 1, B970 2; B970 1, C970 2; C970 1, A970 2; C970 1, B970 2; C970 1, C970 2])
let () = M970_1.(go [A970; B970 5; C970] (function A970 -> 0 | B970 n -> n + 1 | C970 -> 2) [A970, A970; A970, B970 2; A970, C970; B970 1, A970; B970 1, B970 2; B970 1, C970; C970, A970; C970, B970 2; C970, C970])
let () = print_newline ()

module M971_0 = struct type t = A971 of int | B971 of int | C971 of int end
module M971_1 = struct type t = A971 | B971 of int | C971 of int end
let () = M971_0.(go [A971 5; B971 5; C971 5] (function A971 n -> n + 0 | B971 n -> n + 1 | C971 n -> n + 2) [A971 1, A971 2; A971 1, B971 2; A971 1, C971 2; B971 1, A971 2; B971 1, B971 2; B971 1, C971 2; C971 1, A971 2; C971 1, B971 2; C971 1, C971 2])
let () = M971_1.(go [A971; B971 5; C971 5] (function A971 -> 0 | B971 n -> n + 1 | C971 n -> n + 2) [A971, A971; A971, B971 2; A971, C971 2; B971 1, A971; B971 1, B971 2; B971 1, C971 2; C971 1, A971; C971 1, B971 2; C971 1, C971 2])
let () = print_newline ()

module M972_0 = struct type t = A972 of int | B972 of int | C972 of int end
module M972_1 = struct type t = A972 of int | B972 | C972 end
let () = M972_0.(go [A972 5; B972 5; C972 5] (function A972 n -> n + 0 | B972 n -> n + 1 | C972 n -> n + 2) [A972 1, A972 2; A972 1, B972 2; A972 1, C972 2; B972 1, A972 2; B972 1, B972 2; B972 1, C972 2; C972 1, A972 2; C972 1, B972 2; C972 1, C972 2])
let () = M972_1.(go [A972 5; B972; C972] (function A972 n -> n + 0 | B972 -> 1 | C972 -> 2) [A972 1, A972 2; A972 1, B972; A972 1, C972; B972, A972 2; B972, B972; B972, C972; C972, A972 2; C972, B972; C972, C972])
let () = print_newline ()

module M973_0 = struct type t = A973 of int | B973 of int | C973 of int end
module M973_1 = struct type t = A973 of int | B973 | C973 of int end
let () = M973_0.(go [A973 5; B973 5; C973 5] (function A973 n -> n + 0 | B973 n -> n + 1 | C973 n -> n + 2) [A973 1, A973 2; A973 1, B973 2; A973 1, C973 2; B973 1, A973 2; B973 1, B973 2; B973 1, C973 2; C973 1, A973 2; C973 1, B973 2; C973 1, C973 2])
let () = M973_1.(go [A973 5; B973; C973 5] (function A973 n -> n + 0 | B973 -> 1 | C973 n -> n + 2) [A973 1, A973 2; A973 1, B973; A973 1, C973 2; B973, A973 2; B973, B973; B973, C973 2; C973 1, A973 2; C973 1, B973; C973 1, C973 2])
let () = print_newline ()

module M974_0 = struct type t = A974 of int | B974 of int | C974 of int end
module M974_1 = struct type t = A974 of int | B974 of int | C974 end
let () = M974_0.(go [A974 5; B974 5; C974 5] (function A974 n -> n + 0 | B974 n -> n + 1 | C974 n -> n + 2) [A974 1, A974 2; A974 1, B974 2; A974 1, C974 2; B974 1, A974 2; B974 1, B974 2; B974 1, C974 2; C974 1, A974 2; C974 1, B974 2; C974 1, C974 2])
let () = M974_1.(go [A974 5; B974 5; C974] (function A974 n -> n + 0 | B974 n -> n + 1 | C974 -> 2) [A974 1, A974 2; A974 1, B974 2; A974 1, C974; B974 1, A974 2; B974 1, B974 2; B974 1, C974; C974, A974 2; C974, B974 2; C974, C974])
let () = print_newline ()

module M975_0 = struct type t = A975 of int | B975 of int | C975 of int end
module M975_1 = struct type t = A975 of int | B975 of int | C975 of int end
let () = M975_0.(go [A975 5; B975 5; C975 5] (function A975 n -> n + 0 | B975 n -> n + 1 | C975 n -> n + 2) [A975 1, A975 2; A975 1, B975 2; A975 1, C975 2; B975 1, A975 2; B975 1, B975 2; B975 1, C975 2; C975 1, A975 2; C975 1, B975 2; C975 1, C975 2])
let () = M975_1.(go [A975 5; B975 5; C975 5] (function A975 n -> n + 0 | B975 n -> n + 1 | C975 n -> n + 2) [A975 1, A975 2; A975 1, B975 2; A975 1, C975 2; B975 1, A975 2; B975 1, B975 2; B975 1, C975 2; C975 1, A975 2; C975 1, B975 2; C975 1, C975 2])
let () = print_newline ()

module M976_0 = struct type t = A976 of int | B976 of int | C976 of int end
module M976_1 = struct type t = A976 | C976 | B976 end
let () = M976_0.(go [A976 5; B976 5; C976 5] (function A976 n -> n + 0 | B976 n -> n + 1 | C976 n -> n + 2) [A976 1, A976 2; A976 1, B976 2; A976 1, C976 2; B976 1, A976 2; B976 1, B976 2; B976 1, C976 2; C976 1, A976 2; C976 1, B976 2; C976 1, C976 2])
let () = M976_1.(go [A976; C976; B976] (function A976 -> 0 | C976 -> 1 | B976 -> 2) [A976, A976; A976, C976; A976, B976; C976, A976; C976, C976; C976, B976; B976, A976; B976, C976; B976, B976])
let () = print_newline ()

module M977_0 = struct type t = A977 of int | B977 of int | C977 of int end
module M977_1 = struct type t = A977 | C977 | B977 of int end
let () = M977_0.(go [A977 5; B977 5; C977 5] (function A977 n -> n + 0 | B977 n -> n + 1 | C977 n -> n + 2) [A977 1, A977 2; A977 1, B977 2; A977 1, C977 2; B977 1, A977 2; B977 1, B977 2; B977 1, C977 2; C977 1, A977 2; C977 1, B977 2; C977 1, C977 2])
let () = M977_1.(go [A977; C977; B977 5] (function A977 -> 0 | C977 -> 1 | B977 n -> n + 2) [A977, A977; A977, C977; A977, B977 2; C977, A977; C977, C977; C977, B977 2; B977 1, A977; B977 1, C977; B977 1, B977 2])
let () = print_newline ()

module M978_0 = struct type t = A978 of int | B978 of int | C978 of int end
module M978_1 = struct type t = A978 | C978 of int | B978 end
let () = M978_0.(go [A978 5; B978 5; C978 5] (function A978 n -> n + 0 | B978 n -> n + 1 | C978 n -> n + 2) [A978 1, A978 2; A978 1, B978 2; A978 1, C978 2; B978 1, A978 2; B978 1, B978 2; B978 1, C978 2; C978 1, A978 2; C978 1, B978 2; C978 1, C978 2])
let () = M978_1.(go [A978; C978 5; B978] (function A978 -> 0 | C978 n -> n + 1 | B978 -> 2) [A978, A978; A978, C978 2; A978, B978; C978 1, A978; C978 1, C978 2; C978 1, B978; B978, A978; B978, C978 2; B978, B978])
let () = print_newline ()

module M979_0 = struct type t = A979 of int | B979 of int | C979 of int end
module M979_1 = struct type t = A979 | C979 of int | B979 of int end
let () = M979_0.(go [A979 5; B979 5; C979 5] (function A979 n -> n + 0 | B979 n -> n + 1 | C979 n -> n + 2) [A979 1, A979 2; A979 1, B979 2; A979 1, C979 2; B979 1, A979 2; B979 1, B979 2; C979 1, A979 2; C979 1, C979 2])
let () = M979_1.(go [A979; C979 5; B979 5] (function A979 -> 0 | C979 n -> n + 1 | B979 n -> n + 2) [A979, A979; A979, C979 2; A979, B979 2; C979 1, A979; C979 1, C979 2; B979 1, A979; B979 1, B979 2])
let () = print_newline ()

module M980_0 = struct type t = A980 of int | B980 of int | C980 of int end
module M980_1 = struct type t = A980 of int | C980 | B980 end
let () = M980_0.(go [A980 5; B980 5; C980 5] (function A980 n -> n + 0 | B980 n -> n + 1 | C980 n -> n + 2) [A980 1, A980 2; A980 1, B980 2; A980 1, C980 2; B980 1, A980 2; B980 1, B980 2; B980 1, C980 2; C980 1, A980 2; C980 1, B980 2; C980 1, C980 2])
let () = M980_1.(go [A980 5; C980; B980] (function A980 n -> n + 0 | C980 -> 1 | B980 -> 2) [A980 1, A980 2; A980 1, C980; A980 1, B980; C980, A980 2; C980, C980; C980, B980; B980, A980 2; B980, C980; B980, B980])
let () = print_newline ()

module M981_0 = struct type t = A981 of int | B981 of int | C981 of int end
module M981_1 = struct type t = A981 of int | C981 | B981 of int end
let () = M981_0.(go [A981 5; B981 5; C981 5] (function A981 n -> n + 0 | B981 n -> n + 1 | C981 n -> n + 2) [A981 1, A981 2; A981 1, B981 2; A981 1, C981 2; B981 1, A981 2; B981 1, B981 2; B981 1, C981 2; C981 1, A981 2; C981 1, B981 2; C981 1, C981 2])
let () = M981_1.(go [A981 5; C981; B981 5] (function A981 n -> n + 0 | C981 -> 1 | B981 n -> n + 2) [A981 1, A981 2; A981 1, C981; A981 1, B981 2; C981, A981 2; C981, C981; C981, B981 2; B981 1, A981 2; B981 1, C981; B981 1, B981 2])
let () = print_newline ()

module M982_0 = struct type t = A982 of int | B982 of int | C982 of int end
module M982_1 = struct type t = A982 of int | C982 of int | B982 end
let () = M982_0.(go [A982 5; B982 5; C982 5] (function A982 n -> n + 0 | B982 n -> n + 1 | C982 n -> n + 2) [A982 1, A982 2; A982 1, B982 2; A982 1, C982 2; B982 1, A982 2; B982 1, B982 2; B982 1, C982 2; C982 1, A982 2; C982 1, B982 2; C982 1, C982 2])
let () = M982_1.(go [A982 5; C982 5; B982] (function A982 n -> n + 0 | C982 n -> n + 1 | B982 -> 2) [A982 1, A982 2; A982 1, C982 2; A982 1, B982; C982 1, A982 2; C982 1, C982 2; C982 1, B982; B982, A982 2; B982, C982 2; B982, B982])
let () = print_newline ()

module M983_0 = struct type t = A983 of int | B983 of int | C983 of int end
module M983_1 = struct type t = A983 of int | C983 of int | B983 of int end
let () = M983_0.(go [A983 5; B983 5; C983 5] (function A983 n -> n + 0 | B983 n -> n + 1 | C983 n -> n + 2) [A983 1, A983 2; A983 1, B983 2; A983 1, C983 2; B983 1, A983 2; B983 1, B983 2; C983 1, A983 2; C983 1, C983 2])
let () = M983_1.(go [A983 5; C983 5; B983 5] (function A983 n -> n + 0 | C983 n -> n + 1 | B983 n -> n + 2) [A983 1, A983 2; A983 1, C983 2; A983 1, B983 2; C983 1, A983 2; C983 1, C983 2; B983 1, A983 2; B983 1, B983 2])
let () = print_newline ()

module M984_0 = struct type t = A984 of int | B984 of int | C984 of int end
module M984_1 = struct type t = B984 | A984 | C984 end
let () = M984_0.(go [A984 5; B984 5; C984 5] (function A984 n -> n + 0 | B984 n -> n + 1 | C984 n -> n + 2) [A984 1, A984 2; A984 1, B984 2; A984 1, C984 2; B984 1, A984 2; B984 1, B984 2; B984 1, C984 2; C984 1, A984 2; C984 1, B984 2; C984 1, C984 2])
let () = M984_1.(go [B984; A984; C984] (function B984 -> 0 | A984 -> 1 | C984 -> 2) [B984, B984; B984, A984; B984, C984; A984, B984; A984, A984; A984, C984; C984, B984; C984, A984; C984, C984])
let () = print_newline ()

module M985_0 = struct type t = A985 of int | B985 of int | C985 of int end
module M985_1 = struct type t = B985 | A985 | C985 of int end
let () = M985_0.(go [A985 5; B985 5; C985 5] (function A985 n -> n + 0 | B985 n -> n + 1 | C985 n -> n + 2) [A985 1, A985 2; A985 1, B985 2; A985 1, C985 2; B985 1, A985 2; B985 1, B985 2; B985 1, C985 2; C985 1, A985 2; C985 1, B985 2; C985 1, C985 2])
let () = M985_1.(go [B985; A985; C985 5] (function B985 -> 0 | A985 -> 1 | C985 n -> n + 2) [B985, B985; B985, A985; B985, C985 2; A985, B985; A985, A985; A985, C985 2; C985 1, B985; C985 1, A985; C985 1, C985 2])
let () = print_newline ()

module M986_0 = struct type t = A986 of int | B986 of int | C986 of int end
module M986_1 = struct type t = B986 | A986 of int | C986 end
let () = M986_0.(go [A986 5; B986 5; C986 5] (function A986 n -> n + 0 | B986 n -> n + 1 | C986 n -> n + 2) [A986 1, A986 2; A986 1, B986 2; A986 1, C986 2; B986 1, A986 2; B986 1, B986 2; B986 1, C986 2; C986 1, A986 2; C986 1, B986 2; C986 1, C986 2])
let () = M986_1.(go [B986; A986 5; C986] (function B986 -> 0 | A986 n -> n + 1 | C986 -> 2) [B986, B986; B986, A986 2; B986, C986; A986 1, B986; A986 1, A986 2; A986 1, C986; C986, B986; C986, A986 2; C986, C986])
let () = print_newline ()

module M987_0 = struct type t = A987 of int | B987 of int | C987 of int end
module M987_1 = struct type t = B987 | A987 of int | C987 of int end
let () = M987_0.(go [A987 5; B987 5; C987 5] (function A987 n -> n + 0 | B987 n -> n + 1 | C987 n -> n + 2) [A987 1, A987 2; A987 1, B987 2; A987 1, C987 2; B987 1, A987 2; B987 1, B987 2; B987 1, C987 2; C987 1, A987 2; C987 1, B987 2; C987 1, C987 2])
let () = M987_1.(go [B987; A987 5; C987 5] (function B987 -> 0 | A987 n -> n + 1 | C987 n -> n + 2) [B987, B987; B987, A987 2; B987, C987 2; A987 1, B987; A987 1, A987 2; A987 1, C987 2; C987 1, B987; C987 1, A987 2; C987 1, C987 2])
let () = print_newline ()

module M988_0 = struct type t = A988 of int | B988 of int | C988 of int end
module M988_1 = struct type t = B988 of int | A988 | C988 end
let () = M988_0.(go [A988 5; B988 5; C988 5] (function A988 n -> n + 0 | B988 n -> n + 1 | C988 n -> n + 2) [A988 1, A988 2; A988 1, B988 2; A988 1, C988 2; B988 1, A988 2; B988 1, B988 2; B988 1, C988 2; C988 1, A988 2; C988 1, B988 2; C988 1, C988 2])
let () = M988_1.(go [B988 5; A988; C988] (function B988 n -> n + 0 | A988 -> 1 | C988 -> 2) [B988 1, B988 2; B988 1, A988; B988 1, C988; A988, B988 2; A988, A988; A988, C988; C988, B988 2; C988, A988; C988, C988])
let () = print_newline ()

module M989_0 = struct type t = A989 of int | B989 of int | C989 of int end
module M989_1 = struct type t = B989 of int | A989 | C989 of int end
let () = M989_0.(go [A989 5; B989 5; C989 5] (function A989 n -> n + 0 | B989 n -> n + 1 | C989 n -> n + 2) [A989 1, A989 2; A989 1, B989 2; A989 1, C989 2; B989 1, A989 2; B989 1, B989 2; B989 1, C989 2; C989 1, A989 2; C989 1, B989 2; C989 1, C989 2])
let () = M989_1.(go [B989 5; A989; C989 5] (function B989 n -> n + 0 | A989 -> 1 | C989 n -> n + 2) [B989 1, B989 2; B989 1, A989; B989 1, C989 2; A989, B989 2; A989, A989; A989, C989 2; C989 1, B989 2; C989 1, A989; C989 1, C989 2])
let () = print_newline ()

module M990_0 = struct type t = A990 of int | B990 of int | C990 of int end
module M990_1 = struct type t = B990 of int | A990 of int | C990 end
let () = M990_0.(go [A990 5; B990 5; C990 5] (function A990 n -> n + 0 | B990 n -> n + 1 | C990 n -> n + 2) [A990 1, A990 2; A990 1, C990 2; B990 1, B990 2; B990 1, C990 2; C990 1, A990 2; C990 1, B990 2; C990 1, C990 2])
let () = M990_1.(go [B990 5; A990 5; C990] (function B990 n -> n + 0 | A990 n -> n + 1 | C990 -> 2) [B990 1, B990 2; B990 1, C990; A990 1, A990 2; A990 1, C990; C990, B990 2; C990, A990 2; C990, C990])
let () = print_newline ()

module M991_0 = struct type t = A991 of int | B991 of int | C991 of int end
module M991_1 = struct type t = B991 of int | A991 of int | C991 of int end
let () = M991_0.(go [A991 5; B991 5; C991 5] (function A991 n -> n + 0 | B991 n -> n + 1 | C991 n -> n + 2) [A991 1, A991 2; A991 1, C991 2; B991 1, B991 2; B991 1, C991 2; C991 1, A991 2; C991 1, B991 2; C991 1, C991 2])
let () = M991_1.(go [B991 5; A991 5; C991 5] (function B991 n -> n + 0 | A991 n -> n + 1 | C991 n -> n + 2) [B991 1, B991 2; B991 1, C991 2; A991 1, A991 2; A991 1, C991 2; C991 1, B991 2; C991 1, A991 2; C991 1, C991 2])
let () = print_newline ()

module M992_0 = struct type t = A992 of int | B992 of int | C992 of int end
module M992_1 = struct type t = B992 | C992 | A992 end
let () = M992_0.(go [A992 5; B992 5; C992 5] (function A992 n -> n + 0 | B992 n -> n + 1 | C992 n -> n + 2) [A992 1, A992 2; A992 1, B992 2; A992 1, C992 2; B992 1, A992 2; B992 1, B992 2; B992 1, C992 2; C992 1, A992 2; C992 1, B992 2; C992 1, C992 2])
let () = M992_1.(go [B992; C992; A992] (function B992 -> 0 | C992 -> 1 | A992 -> 2) [B992, B992; B992, C992; B992, A992; C992, B992; C992, C992; C992, A992; A992, B992; A992, C992; A992, A992])
let () = print_newline ()

module M993_0 = struct type t = A993 of int | B993 of int | C993 of int end
module M993_1 = struct type t = B993 | C993 | A993 of int end
let () = M993_0.(go [A993 5; B993 5; C993 5] (function A993 n -> n + 0 | B993 n -> n + 1 | C993 n -> n + 2) [A993 1, A993 2; A993 1, B993 2; A993 1, C993 2; B993 1, A993 2; B993 1, B993 2; B993 1, C993 2; C993 1, A993 2; C993 1, B993 2; C993 1, C993 2])
let () = M993_1.(go [B993; C993; A993 5] (function B993 -> 0 | C993 -> 1 | A993 n -> n + 2) [B993, B993; B993, C993; B993, A993 2; C993, B993; C993, C993; C993, A993 2; A993 1, B993; A993 1, C993; A993 1, A993 2])
let () = print_newline ()

module M994_0 = struct type t = A994 of int | B994 of int | C994 of int end
module M994_1 = struct type t = B994 | C994 of int | A994 end
let () = M994_0.(go [A994 5; B994 5; C994 5] (function A994 n -> n + 0 | B994 n -> n + 1 | C994 n -> n + 2) [A994 1, A994 2; A994 1, B994 2; A994 1, C994 2; B994 1, A994 2; B994 1, B994 2; B994 1, C994 2; C994 1, A994 2; C994 1, B994 2; C994 1, C994 2])
let () = M994_1.(go [B994; C994 5; A994] (function B994 -> 0 | C994 n -> n + 1 | A994 -> 2) [B994, B994; B994, C994 2; B994, A994; C994 1, B994; C994 1, C994 2; C994 1, A994; A994, B994; A994, C994 2; A994, A994])
let () = print_newline ()

module M995_0 = struct type t = A995 of int | B995 of int | C995 of int end
module M995_1 = struct type t = B995 | C995 of int | A995 of int end
let () = M995_0.(go [A995 5; B995 5; C995 5] (function A995 n -> n + 0 | B995 n -> n + 1 | C995 n -> n + 2) [A995 1, A995 2; A995 1, B995 2; B995 1, A995 2; B995 1, B995 2; B995 1, C995 2; C995 1, B995 2; C995 1, C995 2])
let () = M995_1.(go [B995; C995 5; A995 5] (function B995 -> 0 | C995 n -> n + 1 | A995 n -> n + 2) [B995, B995; B995, C995 2; B995, A995 2; C995 1, B995; C995 1, C995 2; A995 1, B995; A995 1, A995 2])
let () = print_newline ()

module M996_0 = struct type t = A996 of int | B996 of int | C996 of int end
module M996_1 = struct type t = B996 of int | C996 | A996 end
let () = M996_0.(go [A996 5; B996 5; C996 5] (function A996 n -> n + 0 | B996 n -> n + 1 | C996 n -> n + 2) [A996 1, A996 2; A996 1, B996 2; A996 1, C996 2; B996 1, A996 2; B996 1, B996 2; B996 1, C996 2; C996 1, A996 2; C996 1, B996 2; C996 1, C996 2])
let () = M996_1.(go [B996 5; C996; A996] (function B996 n -> n + 0 | C996 -> 1 | A996 -> 2) [B996 1, B996 2; B996 1, C996; B996 1, A996; C996, B996 2; C996, C996; C996, A996; A996, B996 2; A996, C996; A996, A996])
let () = print_newline ()

module M997_0 = struct type t = A997 of int | B997 of int | C997 of int end
module M997_1 = struct type t = B997 of int | C997 | A997 of int end
let () = M997_0.(go [A997 5; B997 5; C997 5] (function A997 n -> n + 0 | B997 n -> n + 1 | C997 n -> n + 2) [A997 1, A997 2; A997 1, C997 2; B997 1, B997 2; B997 1, C997 2; C997 1, A997 2; C997 1, B997 2; C997 1, C997 2])
let () = M997_1.(go [B997 5; C997; A997 5] (function B997 n -> n + 0 | C997 -> 1 | A997 n -> n + 2) [B997 1, B997 2; B997 1, C997; C997, B997 2; C997, C997; C997, A997 2; A997 1, C997; A997 1, A997 2])
let () = print_newline ()

module M998_0 = struct type t = A998 of int | B998 of int | C998 of int end
module M998_1 = struct type t = B998 of int | C998 of int | A998 end
let () = M998_0.(go [A998 5; B998 5; C998 5] (function A998 n -> n + 0 | B998 n -> n + 1 | C998 n -> n + 2) [A998 1, A998 2; A998 1, B998 2; A998 1, C998 2; B998 1, A998 2; B998 1, B998 2; B998 1, C998 2; C998 1, A998 2; C998 1, B998 2; C998 1, C998 2])
let () = M998_1.(go [B998 5; C998 5; A998] (function B998 n -> n + 0 | C998 n -> n + 1 | A998 -> 2) [B998 1, B998 2; B998 1, C998 2; B998 1, A998; C998 1, B998 2; C998 1, C998 2; C998 1, A998; A998, B998 2; A998, C998 2; A998, A998])
let () = print_newline ()

module M999_0 = struct type t = A999 of int | B999 of int | C999 of int end
module M999_1 = struct type t = B999 of int | C999 of int | A999 of int end
let () = M999_0.(go [A999 5; B999 5; C999 5] (function A999 n -> n + 0 | B999 n -> n + 1 | C999 n -> n + 2) [A999 1, A999 2; B999 1, B999 2; B999 1, C999 2; C999 1, B999 2; C999 1, C999 2])
let () = M999_1.(go [B999 5; C999 5; A999 5] (function B999 n -> n + 0 | C999 n -> n + 1 | A999 n -> n + 2) [B999 1, B999 2; B999 1, C999 2; C999 1, B999 2; C999 1, C999 2; A999 1, A999 2])
let () = print_newline ()

module M1000_0 = struct type t = A1000 of int | B1000 of int | C1000 of int end
module M1000_1 = struct type t = C1000 | A1000 | B1000 end
let () = M1000_0.(go [A1000 5; B1000 5; C1000 5] (function A1000 n -> n + 0 | B1000 n -> n + 1 | C1000 n -> n + 2) [A1000 1, A1000 2; A1000 1, B1000 2; A1000 1, C1000 2; B1000 1, A1000 2; B1000 1, B1000 2; B1000 1, C1000 2; C1000 1, A1000 2; C1000 1, B1000 2; C1000 1, C1000 2])
let () = M1000_1.(go [C1000; A1000; B1000] (function C1000 -> 0 | A1000 -> 1 | B1000 -> 2) [C1000, C1000; C1000, A1000; C1000, B1000; A1000, C1000; A1000, A1000; A1000, B1000; B1000, C1000; B1000, A1000; B1000, B1000])
let () = print_newline ()

module M1001_0 = struct type t = A1001 of int | B1001 of int | C1001 of int end
module M1001_1 = struct type t = C1001 | A1001 | B1001 of int end
let () = M1001_0.(go [A1001 5; B1001 5; C1001 5] (function A1001 n -> n + 0 | B1001 n -> n + 1 | C1001 n -> n + 2) [A1001 1, A1001 2; A1001 1, B1001 2; A1001 1, C1001 2; B1001 1, A1001 2; B1001 1, B1001 2; B1001 1, C1001 2; C1001 1, A1001 2; C1001 1, B1001 2; C1001 1, C1001 2])
let () = M1001_1.(go [C1001; A1001; B1001 5] (function C1001 -> 0 | A1001 -> 1 | B1001 n -> n + 2) [C1001, C1001; C1001, A1001; C1001, B1001 2; A1001, C1001; A1001, A1001; A1001, B1001 2; B1001 1, C1001; B1001 1, A1001; B1001 1, B1001 2])
let () = print_newline ()

module M1002_0 = struct type t = A1002 of int | B1002 of int | C1002 of int end
module M1002_1 = struct type t = C1002 | A1002 of int | B1002 end
let () = M1002_0.(go [A1002 5; B1002 5; C1002 5] (function A1002 n -> n + 0 | B1002 n -> n + 1 | C1002 n -> n + 2) [A1002 1, A1002 2; A1002 1, B1002 2; A1002 1, C1002 2; B1002 1, A1002 2; B1002 1, B1002 2; B1002 1, C1002 2; C1002 1, A1002 2; C1002 1, B1002 2; C1002 1, C1002 2])
let () = M1002_1.(go [C1002; A1002 5; B1002] (function C1002 -> 0 | A1002 n -> n + 1 | B1002 -> 2) [C1002, C1002; C1002, A1002 2; C1002, B1002; A1002 1, C1002; A1002 1, A1002 2; A1002 1, B1002; B1002, C1002; B1002, A1002 2; B1002, B1002])
let () = print_newline ()

module M1003_0 = struct type t = A1003 of int | B1003 of int | C1003 of int end
module M1003_1 = struct type t = C1003 | A1003 of int | B1003 of int end
let () = M1003_0.(go [A1003 5; B1003 5; C1003 5] (function A1003 n -> n + 0 | B1003 n -> n + 1 | C1003 n -> n + 2) [A1003 1, A1003 2; A1003 1, B1003 2; A1003 1, C1003 2; B1003 1, A1003 2; B1003 1, B1003 2; B1003 1, C1003 2; C1003 1, A1003 2; C1003 1, B1003 2; C1003 1, C1003 2])
let () = M1003_1.(go [C1003; A1003 5; B1003 5] (function C1003 -> 0 | A1003 n -> n + 1 | B1003 n -> n + 2) [C1003, C1003; C1003, A1003 2; C1003, B1003 2; A1003 1, C1003; A1003 1, A1003 2; A1003 1, B1003 2; B1003 1, C1003; B1003 1, A1003 2; B1003 1, B1003 2])
let () = print_newline ()

module M1004_0 = struct type t = A1004 of int | B1004 of int | C1004 of int end
module M1004_1 = struct type t = C1004 of int | A1004 | B1004 end
let () = M1004_0.(go [A1004 5; B1004 5; C1004 5] (function A1004 n -> n + 0 | B1004 n -> n + 1 | C1004 n -> n + 2) [A1004 1, A1004 2; A1004 1, B1004 2; A1004 1, C1004 2; B1004 1, A1004 2; B1004 1, B1004 2; B1004 1, C1004 2; C1004 1, A1004 2; C1004 1, B1004 2; C1004 1, C1004 2])
let () = M1004_1.(go [C1004 5; A1004; B1004] (function C1004 n -> n + 0 | A1004 -> 1 | B1004 -> 2) [C1004 1, C1004 2; C1004 1, A1004; C1004 1, B1004; A1004, C1004 2; A1004, A1004; A1004, B1004; B1004, C1004 2; B1004, A1004; B1004, B1004])
let () = print_newline ()

module M1005_0 = struct type t = A1005 of int | B1005 of int | C1005 of int end
module M1005_1 = struct type t = C1005 of int | A1005 | B1005 of int end
let () = M1005_0.(go [A1005 5; B1005 5; C1005 5] (function A1005 n -> n + 0 | B1005 n -> n + 1 | C1005 n -> n + 2) [A1005 1, A1005 2; A1005 1, B1005 2; A1005 1, C1005 2; B1005 1, A1005 2; B1005 1, B1005 2; C1005 1, A1005 2; C1005 1, C1005 2])
let () = M1005_1.(go [C1005 5; A1005; B1005 5] (function C1005 n -> n + 0 | A1005 -> 1 | B1005 n -> n + 2) [C1005 1, C1005 2; C1005 1, A1005; A1005, C1005 2; A1005, A1005; A1005, B1005 2; B1005 1, A1005; B1005 1, B1005 2])
let () = print_newline ()

module M1006_0 = struct type t = A1006 of int | B1006 of int | C1006 of int end
module M1006_1 = struct type t = C1006 of int | A1006 of int | B1006 end
let () = M1006_0.(go [A1006 5; B1006 5; C1006 5] (function A1006 n -> n + 0 | B1006 n -> n + 1 | C1006 n -> n + 2) [A1006 1, A1006 2; A1006 1, B1006 2; B1006 1, A1006 2; B1006 1, B1006 2; B1006 1, C1006 2; C1006 1, B1006 2; C1006 1, C1006 2])
let () = M1006_1.(go [C1006 5; A1006 5; B1006] (function C1006 n -> n + 0 | A1006 n -> n + 1 | B1006 -> 2) [C1006 1, C1006 2; C1006 1, B1006; A1006 1, A1006 2; A1006 1, B1006; B1006, C1006 2; B1006, A1006 2; B1006, B1006])
let () = print_newline ()

module M1007_0 = struct type t = A1007 of int | B1007 of int | C1007 of int end
module M1007_1 = struct type t = C1007 of int | A1007 of int | B1007 of int end
let () = M1007_0.(go [A1007 5; B1007 5; C1007 5] (function A1007 n -> n + 0 | B1007 n -> n + 1 | C1007 n -> n + 2) [A1007 1, A1007 2; A1007 1, B1007 2; B1007 1, A1007 2; B1007 1, B1007 2; C1007 1, C1007 2])
let () = M1007_1.(go [C1007 5; A1007 5; B1007 5] (function C1007 n -> n + 0 | A1007 n -> n + 1 | B1007 n -> n + 2) [C1007 1, C1007 2; A1007 1, A1007 2; A1007 1, B1007 2; B1007 1, A1007 2; B1007 1, B1007 2])
let () = print_newline ()

module M1008_0 = struct type t = A1008 of int | B1008 of int | C1008 of int end
module M1008_1 = struct type t = C1008 | B1008 | A1008 end
let () = M1008_0.(go [A1008 5; B1008 5; C1008 5] (function A1008 n -> n + 0 | B1008 n -> n + 1 | C1008 n -> n + 2) [A1008 1, A1008 2; A1008 1, B1008 2; A1008 1, C1008 2; B1008 1, A1008 2; B1008 1, B1008 2; B1008 1, C1008 2; C1008 1, A1008 2; C1008 1, B1008 2; C1008 1, C1008 2])
let () = M1008_1.(go [C1008; B1008; A1008] (function C1008 -> 0 | B1008 -> 1 | A1008 -> 2) [C1008, C1008; C1008, B1008; C1008, A1008; B1008, C1008; B1008, B1008; B1008, A1008; A1008, C1008; A1008, B1008; A1008, A1008])
let () = print_newline ()

module M1009_0 = struct type t = A1009 of int | B1009 of int | C1009 of int end
module M1009_1 = struct type t = C1009 | B1009 | A1009 of int end
let () = M1009_0.(go [A1009 5; B1009 5; C1009 5] (function A1009 n -> n + 0 | B1009 n -> n + 1 | C1009 n -> n + 2) [A1009 1, A1009 2; A1009 1, B1009 2; A1009 1, C1009 2; B1009 1, A1009 2; B1009 1, B1009 2; B1009 1, C1009 2; C1009 1, A1009 2; C1009 1, B1009 2; C1009 1, C1009 2])
let () = M1009_1.(go [C1009; B1009; A1009 5] (function C1009 -> 0 | B1009 -> 1 | A1009 n -> n + 2) [C1009, C1009; C1009, B1009; C1009, A1009 2; B1009, C1009; B1009, B1009; B1009, A1009 2; A1009 1, C1009; A1009 1, B1009; A1009 1, A1009 2])
let () = print_newline ()

module M1010_0 = struct type t = A1010 of int | B1010 of int | C1010 of int end
module M1010_1 = struct type t = C1010 | B1010 of int | A1010 end
let () = M1010_0.(go [A1010 5; B1010 5; C1010 5] (function A1010 n -> n + 0 | B1010 n -> n + 1 | C1010 n -> n + 2) [A1010 1, A1010 2; A1010 1, B1010 2; A1010 1, C1010 2; B1010 1, A1010 2; B1010 1, B1010 2; B1010 1, C1010 2; C1010 1, A1010 2; C1010 1, B1010 2; C1010 1, C1010 2])
let () = M1010_1.(go [C1010; B1010 5; A1010] (function C1010 -> 0 | B1010 n -> n + 1 | A1010 -> 2) [C1010, C1010; C1010, B1010 2; C1010, A1010; B1010 1, C1010; B1010 1, B1010 2; B1010 1, A1010; A1010, C1010; A1010, B1010 2; A1010, A1010])
let () = print_newline ()

module M1011_0 = struct type t = A1011 of int | B1011 of int | C1011 of int end
module M1011_1 = struct type t = C1011 | B1011 of int | A1011 of int end
let () = M1011_0.(go [A1011 5; B1011 5; C1011 5] (function A1011 n -> n + 0 | B1011 n -> n + 1 | C1011 n -> n + 2) [A1011 1, A1011 2; A1011 1, C1011 2; B1011 1, B1011 2; B1011 1, C1011 2; C1011 1, A1011 2; C1011 1, B1011 2; C1011 1, C1011 2])
let () = M1011_1.(go [C1011; B1011 5; A1011 5] (function C1011 -> 0 | B1011 n -> n + 1 | A1011 n -> n + 2) [C1011, C1011; C1011, B1011 2; C1011, A1011 2; B1011 1, C1011; B1011 1, B1011 2; A1011 1, C1011; A1011 1, A1011 2])
let () = print_newline ()

module M1012_0 = struct type t = A1012 of int | B1012 of int | C1012 of int end
module M1012_1 = struct type t = C1012 of int | B1012 | A1012 end
let () = M1012_0.(go [A1012 5; B1012 5; C1012 5] (function A1012 n -> n + 0 | B1012 n -> n + 1 | C1012 n -> n + 2) [A1012 1, A1012 2; A1012 1, B1012 2; A1012 1, C1012 2; B1012 1, A1012 2; B1012 1, B1012 2; B1012 1, C1012 2; C1012 1, A1012 2; C1012 1, B1012 2; C1012 1, C1012 2])
let () = M1012_1.(go [C1012 5; B1012; A1012] (function C1012 n -> n + 0 | B1012 -> 1 | A1012 -> 2) [C1012 1, C1012 2; C1012 1, B1012; C1012 1, A1012; B1012, C1012 2; B1012, B1012; B1012, A1012; A1012, C1012 2; A1012, B1012; A1012, A1012])
let () = print_newline ()

module M1013_0 = struct type t = A1013 of int | B1013 of int | C1013 of int end
module M1013_1 = struct type t = C1013 of int | B1013 | A1013 of int end
let () = M1013_0.(go [A1013 5; B1013 5; C1013 5] (function A1013 n -> n + 0 | B1013 n -> n + 1 | C1013 n -> n + 2) [A1013 1, A1013 2; A1013 1, B1013 2; B1013 1, A1013 2; B1013 1, B1013 2; B1013 1, C1013 2; C1013 1, B1013 2; C1013 1, C1013 2])
let () = M1013_1.(go [C1013 5; B1013; A1013 5] (function C1013 n -> n + 0 | B1013 -> 1 | A1013 n -> n + 2) [C1013 1, C1013 2; C1013 1, B1013; B1013, C1013 2; B1013, B1013; B1013, A1013 2; A1013 1, B1013; A1013 1, A1013 2])
let () = print_newline ()

module M1014_0 = struct type t = A1014 of int | B1014 of int | C1014 of int end
module M1014_1 = struct type t = C1014 of int | B1014 of int | A1014 end
let () = M1014_0.(go [A1014 5; B1014 5; C1014 5] (function A1014 n -> n + 0 | B1014 n -> n + 1 | C1014 n -> n + 2) [A1014 1, A1014 2; A1014 1, B1014 2; A1014 1, C1014 2; B1014 1, A1014 2; B1014 1, B1014 2; C1014 1, A1014 2; C1014 1, C1014 2])
let () = M1014_1.(go [C1014 5; B1014 5; A1014] (function C1014 n -> n + 0 | B1014 n -> n + 1 | A1014 -> 2) [C1014 1, C1014 2; C1014 1, A1014; B1014 1, B1014 2; B1014 1, A1014; A1014, C1014 2; A1014, B1014 2; A1014, A1014])
let () = print_newline ()

module M1015_0 = struct type t = A1015 of int | B1015 of int | C1015 of int end
module M1015_1 = struct type t = C1015 of int | B1015 of int | A1015 of int end
let () = M1015_0.(go [A1015 5; B1015 5; C1015 5] (function A1015 n -> n + 0 | B1015 n -> n + 1 | C1015 n -> n + 2) [A1015 1, A1015 2; B1015 1, B1015 2; C1015 1, C1015 2])
let () = M1015_1.(go [C1015 5; B1015 5; A1015 5] (function C1015 n -> n + 0 | B1015 n -> n + 1 | A1015 n -> n + 2) [C1015 1, C1015 2; B1015 1, B1015 2; A1015 1, A1015 2])
let () = print_newline ()
