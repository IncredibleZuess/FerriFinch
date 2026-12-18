INCLUDE "memory.x"
INCLUDE "alias.x"

/* esp-hal 1.2.2 puts __pre_init in IRAM but shares its assembly literals
   with __post_init in flash. Keep both within backward L32R range. */
SECTIONS {
  .hal_init : ALIGN(4) {
    *libesp_hal-*.rlib:(.literal)
    *libesp_hal-*.rlib:(.text.__post_init)
    . = ALIGN(4);
  } > RWTEXT

  /* IRAM and DRAM alias the same SRAM. Account for the extra IRAM
     before esp32s3.x reserves space for vectors and .rwtext. */
  .hal_init_dummy (NOLOAD) : {
    . += SIZEOF(.hal_init);
  } > RWDATA
} INSERT BEFORE .rwtext;

INCLUDE "esp32s3.x"
INCLUDE "hal-defaults.x"
