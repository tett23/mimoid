module Main

type Shape =
  | Circle of float
  | Sq of int

type Color =
  | Red
  | Green of int
  | Blue of string * float
  | Black

type Level =
  | Low = 1
  | High = 5

type Point = { X: int; Y: float }

type Tree<'a> =
  | Leaf
  | Node of Tree<'a> * 'a * Tree<'a>

type Pair<'a, 'b> = { First: 'a; Second: 'b }

type Counter(start: float) =
  let mutable count = start
  member _.Count = count
  member _.Scaled(by: float) = count * by

let notANumber = 0.0 / 0.0
let unbounded = 1.0 / 0.0

let area s =
  match s with
  | Circle r -> r * r
  | Sq n -> float n

let rec last xs =
  match xs with
  | [ x ] -> x
  | _ :: t -> last t
  | [] -> failwith "empty"

let twice x = x + x
let halve x = x / 2.0
let apply f x = f x
let swap (a, b) = (b, a)

let rec depth t =
  match t with
  | Leaf -> 0
  | Node(l, _, r) -> 1 + max (depth l) (depth r)

let rec insert v t =
  match t with
  | Leaf -> Node(Leaf, v, Leaf)
  | Node(l, w, r) -> if v < w then Node(insert v l, w, r) else Node(l, w, insert v r)

let (|Positive|Negative|) x = if x >= 0.0 then Positive x else Negative(-x)

let magnitude x =
  match x with
  | Positive v -> v
  | Negative v -> v

let average (xs: float list) =
  let mutable total = 0.0
  let mutable n = 0
  for x in xs do
    total <- total + x
    n <- n + 1
  total / float n

let arithmetic () =
  printfn "%b" (area (Circle 2.5) = 6.25)
  printfn "%b" (area (Sq 2) = 2.0)
  printfn "%b" (area (Circle 2.5) > 6.0)
  printfn "%b" (last [ 1.5; 2.5 ] + 1.0 = 3.5)
  printfn "%b" (snd (1, 2.5) = 2.5)
  printfn "%b" (snd (1, 2.5) * 2.0 = 5.0)
  printfn "%b" (twice 1.5 = 3.0)
  printfn "%b" (halve 5.0 = 2.5)
  printfn "%b" (apply (fun x -> x + 0.5) 1.0 = 1.5)
  printfn "%b" (fst (swap (1, 0.5)) - 0.25 = 0.25)
  printfn "%b" (magnitude -3.5 + magnitude 1.0 = 4.5)
  printfn "%b" (average [ 1.0; 2.0; 4.5 ] = 2.5)
  printfn "%b" ((Counter 1.5).Scaled 3.0 = 4.5)
  printfn "%b" ((Counter 1.5).Count + 1.0 = 2.5)
  printfn "%b" (List.fold (fun a x -> a * x) 1.0 [ 1.5; 2.0; 4.0 ] = 12.0)
  printfn "%b" (([ 1.5; 2.5 ] |> List.map (fun x -> x * 2.0) |> List.fold (+) 0.0) = 8.0)
  printfn "%b" (([| 1.5; 2.5 |]).[1] - 1.0 = 1.5)
  printfn "%b" (-(snd (1, 2.5)) = -2.5)
  printfn "%b" (abs (snd (1, -2.5)) = 2.5)
  printfn "%s" (snd (1, "a") + snd (2, "b"))
  printfn "%d" (int (snd ("a", 7.9)))
  printfn "%b" (float (snd ("a", 7)) / 2.0 = 3.5)
  printfn "%b" (List.map float [ 1; 2 ] = [ 1.0; 2.0 ])
  printfn "%b" (List.map (fun p -> p.Y * 2.0) [ { X = 1; Y = 0.5 } ] = [ 1.0 ])
  let nested = { First = (1, 2.5); Second = Some 1.5 }
  printfn "%b" (snd nested.First + 1.0 = 3.5)
  printfn "%b" (Option.map (fun x -> x + 1.0) nested.Second = Some 2.5)
  printfn "%b" (5.5 % 2.0 = 1.5 && -5.5 % 2.0 = -1.5 && 1e10 % 3.0 = 1.0)
  printfn "%b" (1e300 % 7.0 = 1.0 && 5.5 % unbounded = 5.5)
  printfn "%b" (round 2.5 = 2.0 && round 3.5 = 4.0 && round -2.5 = -2.0 && round 1e300 = 1e300)
  printfn "%d %d %d" (int (round 2.4999)) (int (round 0.5)) (int (round -1.6))

let conversions () =
  let a: float = 1
  let l: float list = [ 1; 2 ]
  let p: float * int = (3, 4)
  let half (x: float) : float = x / 2.0
  let c: float = if a > 0.0 then 3 else 4
  printfn "%b" (a + 0.5 = 1.5)
  printfn "%b" (last l / 4.0 = 0.5)
  printfn "%b" (fst p / 2.0 = 1.5 && snd p / 3 = 1)
  printfn "%b" (half c = 1.5)
  printfn "%d %d %d %d" (int "42") (int " -7 ") (int "0x1F") (int 'a')
  printfn "%d" (try int "4x" with _ -> -1)
  printfn "%d" (try int "2147483648" with _ -> -1)
  printfn "%d" (int "-2147483648")

let equality () =
  printfn "%b %b" ((1, 2.5) = (1, 2.5)) ((1, 2.5) = (1, 2.0))
  printfn "%b %b" ([ 1; 2 ] = [ 1; 2 ]) ([ 1; 2 ] = [ 1; 2; 3 ])
  printfn "%b %b" ([| "a"; "b" |] = [| "a"; "b" |]) ([| "a" |] <> [| "b" |])
  printfn "%b %b" ({ X = 1; Y = 2.0 } = { X = 1; Y = 2.0 }) ({ X = 1; Y = 2.0 } <> { X = 1; Y = 2.0 })
  printfn "%b %b" (Blue("a", 1.0) = Blue("a", 1.0)) (Green 1 = Red)
  printfn "%b %b" (Some "x" = Some "x") (Some "x" = None)
  printfn "%b %b" (Ok 1 = Error "a") ((Ok 1: Result<int, string>) = Ok 1)
  printfn "%b" (insert 2 (insert 1 Leaf) = Node(Leaf, 1, Node(Leaf, 2, Leaf)))
  printfn "%b" ({ First = [ 1.0 ]; Second = 'a' } = { First = [ 1.0 ]; Second = 'a' })
  printfn "%b %b" (0.0 = -0.0) ([ 0.0 ] = [ -0.0 ])
  let n = notANumber
  printfn "%b %b %b %b" (n = n) (n <> n) ([ n ] = [ n ]) ((n, 1) <> (n, 1))
  printfn "%b %b" (snd (1, 'a') = 'a') (snd (1, true) = false)
  printfn "%b" (Level.Low = Level.High)
  printfn "%b" (last [ "a"; "b" ] = "b")

let order () =
  printfn "%b %b %b" ("a" < "b") ("Z" < "a") ("b" <= "a")
  printfn "%b %b %b" ((1, 2) < (1, 3)) ((2, 1) > (1, 9)) ((1, "a") >= (1, "b"))
  printfn "%b %b" ([ 1; 5 ] > [ 1; 2; 3 ]) ([] < [ 1 ])
  printfn "%b %b" ([| 9 |] < [| 1; 2 |]) ([| 1; 5 |] > [| 1; 2 |])
  printfn "%b %b" (Red < Black) (Green 5 > Green 1)
  printfn "%b" ({ X = 1; Y = 2.0 } < { X = 1; Y = 2.5 })
  printfn "%b" (Level.Low < Level.High)
  printfn "%b" (snd ("a", 1.5) < snd ("b", 10.5))
  printfn "%d %d %d" (compare 5 100) (compare 2.5 1.5) (compare 'a' 'd')
  printfn "%d %d %d %d" (compare "a" "c") (compare "ab" "a") (compare "" "abc") (compare "é" "z")
  printfn "%d %d %d" (compare "abc" "ab") (compare "abcd" "abc") (compare "ab" "abcd")
  printfn "%d %d" (compare "é" "éa") (compare "😀" "😀ab")
  printfn "%b" (compare "😀" "�" < 0)
  printfn "%d %d" (compare Red (Blue("x", 1.0))) (compare Black Red)
  printfn "%d %d" (compare None (Some 1)) (compare [ 1; 2 ] [ 1 ])
  printfn "%d %d" (compare [| 1; 2; 3 |] [| 9 |]) (compare (1, "a") (1, "d"))
  let n = notANumber
  printfn "%d %d %d" (compare n n) (compare n 1.0) (compare 1.0 n)
  printfn "%b %b %b" ((n, 1) < (n, 2)) ((n, 1) <= (n, 1)) ((n, 1) > (n, 0))
  printfn "%d %d" (compare (n, 1) (n, 1)) (compare [ 1.0 ] [ n ])
  printfn "%b %b" (min 2.5 1.5 = 1.5) (max 2.5 1.5 = 2.5)
  printfn "%s %s" (min "b" "a") (max "b" "a")
  printfn "%d %d" (snd (min (1, 2) (1, 1))) (List.length (max [ 1 ] [ 1; 2 ]))
  printfn "%b %b" (min n 1.0 = 1.0) (max 1.0 n = 1.0)
  printfn "%d" (depth (insert 1.5 (insert 2.5 (insert 0.5 Leaf))))
  printfn "%d" (List.length (List.sortWith compare [ "b"; "a" ]))
  printfn "%s" (List.head (List.sortWith compare [ "b"; "a" ]))

[<EntryPoint>]
let main _ =
  arithmetic ()
  conversions ()
  equality ()
  order ()
  0
