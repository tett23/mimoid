module Main
type R = { Name: string; C: char }
type E = Naïve of string
let s = "aé😀b"
let same x = x
[<EntryPoint>]
let main _ =
    printfn "%d %d" s.Length (String.length s)
    printfn "%s" s
    printfn "%d %d %d %d %d" (int s.[0]) (int s.[1]) (int s.[2]) (int s.[3]) (int s.[4])
    printfn "%s" (String.map (fun c -> c) s)
    printfn "%d %d" s.[1..2].Length (s.[1..2] + s.[3..3]).Length
    printfn "%b" (s.[0..2] + s.[3..] = s)
    printfn "%s" (s.[0..2] + s.[3..])
    printfn ""
    let t = "日本語"
    printfn "%d %s %c %s" t.Length t t.[1] t.[1..]
    printfn "[%5s][%-5s][%5s]" t t "😀"
    printfn "%A %A %A" s 'é' [ t; "x" ]
    printfn "%A" { Name = s; C = '本' }
    printfn "%A" (Naïve t)
    printfn "%s %s" (string 'é') (string t)
    printfn "%d %d" ("é" + "").Length (string 'é').Length
    printfn "%b %b" ("é" = "é") (same "é" = "e\u0301")
    printfn "%b" (match s with "aé😀b" -> true | _ -> false)
    printfn "%d" (Set.count (Set.ofList [ "é"; "日"; "é" ]))
    printfn "%s" (String.concat "、" [ "é"; "b" ])
    printfn "%d%% %5.2f %x %s" 10 1.5 255 (string 2.5)
    printfn "%d" (try int "１" with e -> printfn "%s" e.Message; 0)
    printfn "%s" (try failwith "é😀" with e -> e.Message)
    printfn "%c" (char 233)
    printfn "%d" (int (char 65535))
    printfn "[%s] [%s] [%s] [%s]" s.[1..] s.[..1] s.[*] s.[1..1]
    printfn "[%s] [%s] [%s] [%s]" "ab".[1..9] "ab".[-3..0] "ab".[2..] "ab".[3..]
    printfn "[%s] [%s] [%s]" "ab".[1..0] "ab".[1.. -1] "ab".[5..9]
    printfn "[%s] [%s] [%s] [%s]" "ab".[.. -1] "ab".[.. -5] "ab".[..9] "ab".[-2.. -1]
    printfn "[%s] [%s] [%s]" "".[0..] "".[0..0] "".[*]
    printfn "%c %d" s.[1..3].[0] s[4..].Length
    printfn "%d" (Seq.length s)
    printfn "%A" [ for c in "é本😀" -> int c ]
    printfn "%s|%s" (String.replicate 3 "本") (String.filter (fun c -> c > 'z') "a日b本")
    printfn "%b %b" (String.exists (fun c -> c = '本') "日本") (String.forall (fun c -> c = '本') "日本")
    printfn "%s" (String.collect (fun c -> string c + "・") "日本")
    printfn "%A" (try string "日本".[2] with e -> e.Message)
    printfn "%d %g %s %s" -2147483648 1e100 (string 123456789012345678901234567890I) (string 1e-7)
    0
