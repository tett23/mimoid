import Control.Exception
import System.Exit
import System.IO.Error

arith :: [ArithException]
arith = [Overflow, Underflow, LossOfPrecision, DivideByZero, Denormal, RatioZeroDenominator]

async :: [AsyncException]
async = [StackOverflow, HeapOverflow, ThreadKilled, UserInterrupt]

codes :: [ExitCode]
codes = [ExitSuccess, ExitFailure (-1), ExitFailure 2]

table :: Ord a => [a] -> IO ()
table xs = do
  print [compare a b | a <- xs, b <- xs]
  print [a == b | a <- xs, b <- xs]

main :: IO ()
main = do
  table arith
  table async
  table codes
  table [ErrorCall "a", ErrorCall "b", ErrorCall ""]
  print codes
  print (Just (ExitFailure 1), [Just ExitSuccess])
  print (userError "a" == userError "a", userError "a" == userError "b")
  print (userError "a" == mkIOError doesNotExistErrorType "f" Nothing (Just "p"))
