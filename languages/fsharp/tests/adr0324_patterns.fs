module Main

module First =
  type Shape =
    | Dot
    | Line of int
  type Shape<'T> =
    | Dot
    | Line of 'T
  let name x = match x with Shape.Dot -> "dot" | Shape.Line _ -> "line"
  let value = name (Shape<string>.Line "a") + name Shape<int>.Dot

module Second =
  type Shape<'T> =
    | Dot
    | Line of 'T
  type Shape =
    | Dot
    | Line of int
  let name x = match x with Shape.Dot -> "dot" | Shape.Line n -> "line " + string n
  let value = name (Shape.Line 2) + name Shape.Dot

module Third =
  type Shape =
    | Dot
    | Extra of int
  type Shape<'T> =
    | Dot
    | Line of 'T
  let name x = match x with Shape.Extra n -> n | _ -> 0
  let value = name (Shape.Extra 2)

[<EntryPoint>]
let main _ =
  printfn "%s" First.value
  printfn "%s" Second.value
  printfn "%d" Third.value
  0
