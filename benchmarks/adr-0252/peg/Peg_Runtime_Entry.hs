-- | The entry of a generated parser for compilers other than GHC (ADR
-- 0136): the value of @PEGHS_CBOR_CST@ of libpeghs (ADR 0135) from the
-- functions of a module that @peg-hs gen@ generated for a grammar with
-- @%syntax@ and labels.
--
-- A binding module passes the functions of the generated module, as
-- @scripts/gen-entry-binding.sh@ writes it:
--
-- @
-- peghs_parse_cbor_cst :: ByteString -> (Int, ByteString)
-- peghs_parse_cbor_cst = parseCborCst G.parseSyntaxRecover G.nameOfSyntaxKind
-- @
module Peg.Runtime.Entry
  ( parseCborCst
  ) where

import Data.ByteString (ByteString)
import Data.Text (Text)
import Peg.Runtime.Cbor (renderInvalidUtf8ErrorCbor)
import Peg.Runtime.Cbor.Direct (renderParseResultCbor)
import Peg.Runtime.Input (Utf8Error (..), decodeInput)
import Peg.Runtime.Internal (SyntaxError)
import Peg.Runtime.Syntax (SyntaxKind, SyntaxNode)

-- | Parse UTF-8 bytes with the @parseSyntaxRecover@ and the
-- @nameOfSyntaxKind@ of a generated module, into the bytes and the code of
-- @PEGHS_CBOR_CST@ of @peghs_parse@:
--
-- * 0 and the CBOR of the CST and the errors, with the AST @null@, when
--   there are no syntax errors;
-- * 1 and the same CBOR when there are syntax errors;
-- * 2 and the CBOR of
--   @{\"error\":\"invalid UTF-8\",\"offset\":O,\"line\":L,\"column\":C}@
--   for bytes that are not UTF-8, without parsing.
--
-- A byte order mark at the start is skipped, as 'decodeInput' does.
parseCborCst
  :: (Text -> (SyntaxNode, [SyntaxError]))
  -- ^ @parseSyntaxRecover@ of the generated module
  -> (SyntaxKind -> Text)
  -- ^ @nameOfSyntaxKind@ of the generated module, the names of the kinds in the CST
  -> ByteString
  -> (Int, ByteString)
parseCborCst parser name bytes = case decodeInput bytes of
  Left (Utf8Error p) -> (2, renderInvalidUtf8ErrorCbor p)
  Right text ->
    let (tree, errs) = parser text
     in (if null errs then 0 else 1, renderParseResultCbor name tree errs Nothing)
