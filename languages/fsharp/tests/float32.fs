module Main

[<EntryPoint>]
let main _ =
  let a, b = 0.1f, 0.2f
  printfn "%.12f %.12f" a (a + b)
  printfn "%.12f %.12f" (a - b) (a * b)
  printfn "%.12f %.12f" (1.0f / 3.0f) (a / 3.0f)
  printfn "%.1f" (16777216.0f + 1.0f)
  printfn "%.1f" (5.5f % 2.0f)
  printfn "%.1f %.1f" (float32 16777217) (float32 16777219)
  printfn "%b %b" (float32 0.1 = 0.1f) (float 0.1f = 0.1)
  printfn "%f %f" (1e38f * 10.0f) (-1e38f * 10.0f)
  printfn "%b %b" (1e-45f / 2.0f = 0.0f) (1e-45f * 1.5f = 3e-45f)
  printfn "%b" (1.1754942e-38f + 1e-45f = 1.17549435e-38f)
  printfn "%.1f %.1f" (abs -2.5f) (max 1.5f 2.5f)
  0
