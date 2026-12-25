module Main

[<Literal>]
let Mask = 0xF0uy

type Level =
  | Low = -1
  | High = 0x1A

type Shape(size: int) =
  member _.Size = size

let sign x =
  match x with
  | 1 -> 10
  | -1 -> 20
  | 0xFF -> 30
  | _ -> 40

[<EntryPoint>]
let main _ =
  printfn "%d %d %d" 0xA1 0xFF 0x1e
  printfn "%d %d" 0b1010_0101 0o17
  printfn "%d" 0xFFFFFFFF
  printfn "%d %d" 0xFFuy 0xFFy
  printfn "%d %d" (-128y) (-2147483648)
  printfn "%d %d" 0x1FL 4294967295u
  printfn "%b" (0x3FF8000000000000LF = 1.5)
  printfn "%d %d" (Mask <<< 1) (0xDEADBEEFu >>> 16)
  printfn "%d %d %d %d" (sign 1) (sign -1) (sign 255) (sign 0)
  printfn "%d %d" (int Level.Low) (int Level.High)
  let shape = Shape 3
  printfn "%b" (shape :? Shape)
  0
