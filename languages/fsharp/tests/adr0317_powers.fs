module Main

[<EntryPoint>]
let main _ =
  let nan = 0.0 / 0.0
  let inf = 1.0 / 0.0
  let x = 3.0
  printfn "%f %f %f" (2.0 ** 3.0) (2.0 ** 3.0 ** 2.0) (-x ** 2.0)
  printfn "%f %f %f %f" (nan ** 0.0) (1.0 ** nan) (-1.0 ** inf) (nan ** 1.0)
  printfn "%f %f %f" (0.0 ** -1.0) (-0.0 ** -1.0) (-0.0 ** -2.0)
  printfn "%f %f" (-8.0 ** 3.0) (-8.0 ** 0.5)
  printfn "%f %f %f %f" (inf ** 2.0) (inf ** -2.0) (-inf ** 3.0) (0.5 ** inf)
  printfn "%s %s" (string (0.1 ** 3.0)) (string (2.0 ** 0.5))
  0
