module Main

let x = 10
let y = 3
let f n = n * 2

let minus () =
  x
  - y

let plus a =
  let b = a
  b
  + y

let twice () =
  let z =
    x
    - y
    - 1
  z

[<EntryPoint>]
let main _ =
  printfn "%A" [ 1.5
                 -0.5 ]
  printfn "%A" [ x
                 -y ]
  printfn "%A" [ x
                 +y ]
  printfn "%A" [ x
                 -y; 5 ]
  printfn "%A" [ 1
                 -2 + 3 ]
  printfn "%A" (x
                -y)
  printfn "%A" [ x
                 - y ]
  printfn "%A" (x
                - y)
  printfn "%A" [ x
                   - y ]
  printfn "%A" [| f 1
                  -y
                  -f 2 |]
  printfn "%A" [ x * 2
                 -y * 2
                 -(x + y) ]
  printfn "%A" [ x -
                 y ]
  printfn "%A" [ x - y; -y ]
  printfn "%A" [
    1
    -1
    +2
    -x
  ]
  printfn "%d %d %d" (minus ()) (plus 1) (twice ())
  let g n =
    f n |> ignore
    -n
  printfn "%d" (g 4)
  let h =
    match x with
    | 10 ->
      ignore y
      -y
    | _ -> 0
  printfn "%d" h
  0
