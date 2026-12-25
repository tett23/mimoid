"""CPU time of each program, compiled by both compilers, in turns (A4 of ADR 0216)."""
import os
import statistics
import subprocess
import sys
import tempfile
import time

RUNS = 5
LIMIT = 1.02
PROGRAMS = {
    # Many small writes, and a file that is written and read in parts.
    "handles": """module Main where
import qualified Data.ByteString as BS
import System.IO
main :: IO ()
main = do
  mapM_ (\\i -> hPutStr stdout (if i `mod` 60 == 0 then "\\n" else "x")) [1 .. 400000 :: Int]
  let block = BS.replicate 1000000 97
  h <- openFile "data.bin" WriteMode
  mapM_ (\\_ -> BS.hPut h block) [1 .. 300 :: Int]
  hClose h
  r <- openFile "data.bin" ReadMode
  let go n = BS.hGetSome r 4096 >>= \\b -> if BS.null b then return n else go (n + BS.length b)
  total <- go (0 :: Int)
  hPutStrLn stderr (show total)
""",
    # Values that wait, chains of them, and values of the top level.
    "thunks": """module Main where
primes :: [Int]
primes = sieve [2 ..]
  where sieve (p : xs) = p : sieve [x | x <- xs, x `mod` p /= 0]
fibs :: [Integer]
fibs = 0 : 1 : zipWith (+) fibs (tail fibs)
main :: IO ()
main = do
  print (primes !! 1500)
  print (length (show (fibs !! 20000)))
  print (foldr (\\x acc -> x + acc) 0 (map (* 2) [1 .. 2000000 :: Int]))
""",
}


def cpu_seconds(exe, cwd):
    before = os.times()
    subprocess.run([exe], cwd=cwd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True)
    after = os.times()
    return after.children_user + after.children_system - before.children_user - before.children_system


def main():
    root = sys.argv[1]
    failed = []
    print("| program | before (s) | after (s) | ratio |\n| --- | --- | --- | --- |")
    for name, source in PROGRAMS.items():
        with tempfile.TemporaryDirectory() as work:
            path = os.path.join(work, "Main.hs")
            with open(path, "w", encoding="utf-8") as f:
                f.write(source)
            times = {}
            for side in ("before", "after"):
                compiler = os.path.join(root, f"t-{side}", "release", "mimoid-hs")
                subprocess.run([compiler, path, "-o", os.path.join(work, side)], check=True)
                times[side] = []
            for i in range(RUNS + 1):
                for side in ("before", "after"):
                    seconds = cpu_seconds(os.path.join(work, side), work)
                    if i > 0:  # The first round fills the caches.
                        times[side].append(seconds)
                    time.sleep(0.2)
            medians = {side: statistics.median(t) for side, t in times.items()}
            ratio = medians["after"] / medians["before"]
            print(f"| {name} | {medians['before']:.3f} | {medians['after']:.3f} | {ratio:.3f} |")
            print(f"{name}: {times}", file=sys.stderr)
            if ratio > LIMIT:
                failed.append(name)
    if failed:
        print(f"\nMore than 2% slower: {', '.join(failed)}")


main()
