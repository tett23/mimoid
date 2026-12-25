module Main
open Errors

let on size action =
  let a = Array.init size (fun i -> i + 1)
  try
    action a
    printfn "%A" a
  with e -> printfn "%s: %A" (message e) a

[<EntryPoint>]
let main _ =
  on 3 (fun a -> Array.fill a 3 0 9)
  on 3 (fun a -> Array.fill a 7 0 9)
  on 3 (fun a -> Array.fill a 1 2 9)
  on 3 (fun a -> Array.fill a 1 5 9)
  on 3 (fun a -> Array.fill a 7 1 9)
  on 3 (fun a -> Array.fill a 3 1 9)
  on 3 (fun a -> Array.fill a -1 2 9)
  on 3 (fun a -> Array.fill a 1 -2 9)
  on 3 (fun a -> Array.fill a -1 -2 9)
  on 3 (fun a -> Array.blit a 0 a 1 2)
  on 3 (fun a -> Array.blit a 1 a 0 2)
  on 3 (fun a -> Array.blit a 1 a 1 2)
  on 3 (fun a -> Array.blit [| 7; 8 |] 0 a 1 2)
  on 3 (fun a -> Array.blit [| 7; 8 |] 0 a 0 5)
  on 3 (fun a -> Array.blit [| 7; 8 |] 0 a 2 2)
  on 3 (fun a -> Array.blit [| 7; 8 |] 1 a 0 2)
  on 3 (fun a -> Array.blit [| 7; 8 |] 2 a 3 0)
  on 3 (fun a -> Array.blit [| 7; 8 |] 3 a 0 0)
  on 3 (fun a -> Array.blit [| 7; 8 |] 0 a 4 0)
  on 3 (fun a -> Array.blit [| 7; 8 |] -1 a -1 -1)
  on 3 (fun a -> Array.blit [| 7; 8 |] -1 a -1 1)
  on 3 (fun a -> Array.blit [| 7; 8 |] 0 a -1 1)
  on 6 (fun a -> Array.blit a 0 a 2 4)
  on 6 (fun a -> Array.blit a 2 a 0 4)
  0
