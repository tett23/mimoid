{-# LANGUAGE CApiFFI #-}
-- The foreign declarations of Golem.Font (ADR 0184 A3), copied from
-- golem 22a95e26a, with the types that they name.
module Font where

import Foreign
import Foreign.C.ConstPtr
import Foreign.C.String
import Foreign.C.Types

data CFont

foreign import capi safe "golem_font.h golem_font_open" c_open :: Ptr Word8 -> CSize -> Word16 -> IO (Ptr CFont)
foreign import capi unsafe "golem_font.h &golem_font_close" c_close :: FunPtr (Ptr CFont -> IO ())
foreign import capi unsafe "golem_font.h golem_font_upem" c_upem :: Ptr CFont -> IO CInt
foreign import capi unsafe "golem_font.h golem_font_fstype" c_fstype :: Ptr CFont -> IO CInt
foreign import capi unsafe "golem_font.h golem_font_is_cff" c_isCff :: Ptr CFont -> IO CInt
foreign import capi unsafe "golem_font.h golem_font_is_cff2" c_isCff2 :: Ptr CFont -> IO CInt
foreign import capi unsafe "golem_font.h golem_font_num_glyphs" c_numGlyphs :: Ptr CFont -> IO CInt
foreign import capi unsafe "golem_font.h golem_font_extents" c_extents :: Ptr CFont -> Ptr Int32 -> Ptr Int32 -> Ptr Int32 -> IO ()
foreign import capi unsafe "golem_font.h golem_font_embox_central" c_emboxCentral :: Ptr CFont -> IO CInt
foreign import capi safe "golem_font.h golem_font_glyph_metrics" c_metrics :: Ptr CFont -> Word32 -> Ptr Int32 -> IO CInt
foreign import capi safe "golem_font.h golem_font_glyph_outline"
  c_outline :: Ptr CFont -> Word32 -> Ptr (Ptr Int32) -> Ptr CSize -> Ptr Word32 -> IO CInt
foreign import capi safe "golem_font.h golem_font_glyph_layer_outline"
  c_layerOutline :: Ptr CFont -> Word32 -> Ptr (Ptr Int32) -> Ptr CSize -> Ptr Word32 -> IO CInt
foreign import capi safe "golem_font.h golem_font_paint_glyph"
  c_paintGlyph :: Ptr CFont -> Word32 -> Ptr (Ptr CDouble) -> Ptr CSize -> Ptr (Ptr CDouble) -> Ptr CSize -> Ptr (Ptr Word8) -> Ptr CSize -> IO CInt
foreign import capi safe "golem_font.h golem_font_has_colour" c_hasColour :: Ptr CFont -> IO CInt
foreign import capi safe "golem_font.h golem_font_glyph_bitmap"
  c_glyphBitmap :: Ptr CFont -> Word32 -> Ptr (Ptr Word8) -> Ptr CSize -> Ptr Int32 -> IO CInt
foreign import capi unsafe "golem_font.h golem_font_variation_glyph" c_variationGlyph :: Ptr CFont -> Word32 -> Word32 -> Ptr Word32 -> IO CInt
foreign import capi unsafe "golem_font.h golem_font_v_origin" c_vOrigin :: Ptr CFont -> Word32 -> Ptr Int32 -> Ptr Int32 -> IO ()
foreign import capi unsafe "golem_font.h golem_font_shape"
  c_shape :: Ptr CFont -> CString -> CInt -> CString -> CString -> CInt -> CString -> CInt -> Ptr Word32 -> Ptr Word32 -> Ptr Int32 -> CInt -> IO CInt
foreign import capi unsafe "golem_font.h golem_font_feature_tags" c_featureTags :: Ptr CFont -> Ptr Word32 -> CInt -> IO CInt
foreign import capi safe "golem_font.h golem_font_subset" c_subset :: Ptr CFont -> Ptr Word32 -> CInt -> Ptr CSize -> IO (Ptr Word8)
foreign import capi unsafe "golem_font.h golem_font_postscript_name" c_psName :: Ptr CFont -> IO CString
foreign import capi unsafe "golem_font.h golem_font_cid" c_cid :: Ptr CFont -> Word32 -> IO Word32
foreign import capi unsafe "golem_font.h golem_font_is_cid_keyed" c_isCidKeyed :: Ptr CFont -> IO CInt
foreign import capi unsafe "golem_font.h golem_font_ros" c_ros :: Ptr CFont -> Ptr (ConstPtr CChar) -> Ptr (ConstPtr CChar) -> Ptr CInt -> IO CInt
foreign import capi unsafe "golem_font.h golem_font_free" c_free :: Ptr Word8 -> IO ()
foreign import capi unsafe "golem_font.h golem_font_axes" c_axes :: Ptr CFont -> Ptr Int32 -> CInt -> IO CInt
foreign import capi unsafe "golem_font.h golem_font_instances" c_instances :: Ptr CFont -> Ptr Int32 -> CInt -> IO CInt
foreign import capi unsafe "golem_font.h golem_font_name" c_name :: Ptr CFont -> CUInt -> CString -> CInt -> IO CInt
foreign import capi unsafe "golem_font.h golem_font_set_coords" c_setCoords :: Ptr CFont -> Ptr Int32 -> CInt -> IO CInt
foreign import capi unsafe "golem_font.h golem_font_coords_for" c_coordsFor :: Ptr CFont -> CInt -> Ptr CFloat -> CInt -> IO CInt
foreign import capi unsafe "golem_font.h golem_font_math_has" c_mathHas :: Ptr CFont -> IO CInt
foreign import capi unsafe "golem_font.h golem_font_math_constant" c_mathConstant :: Ptr CFont -> Word32 -> IO Int32
foreign import capi unsafe "golem_font.h golem_font_math_italics" c_mathItalics :: Ptr CFont -> Word32 -> IO Int32
foreign import capi unsafe "golem_font.h golem_font_math_top_accent" c_mathTopAccent :: Ptr CFont -> Word32 -> IO Int32
foreign import capi unsafe "golem_font.h golem_font_math_extended" c_mathExtended :: Ptr CFont -> Word32 -> IO CInt
foreign import capi unsafe "golem_font.h golem_font_math_kern" c_mathKern :: Ptr CFont -> Word32 -> Int32 -> Int32 -> IO Int32
foreign import capi unsafe "golem_font.h golem_font_math_min_overlap" c_mathMinOverlap :: Ptr CFont -> Int32 -> IO Int32
foreign import capi unsafe "golem_font.h golem_font_math_variants" c_mathVariants :: Ptr CFont -> Word32 -> Int32 -> Ptr Word32 -> Ptr Int32 -> CInt -> IO CInt
foreign import capi unsafe "golem_font.h golem_font_math_assembly" c_mathAssembly :: Ptr CFont -> Word32 -> Int32 -> Ptr Word32 -> Ptr Int32 -> CInt -> Ptr Int32 -> IO CInt
