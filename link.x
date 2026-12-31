/* The code that carries the bytes of the scope, in SRAM: from the flash a
   capture takes longer, since the processor waits at every miss of the
   cache, see PLAN.md. Most of it is of other crates, where `#[ram]` cannot
   be put, so it is found by the names of its functions.

   This is linkall.x of esp-hal with these sections in between: they need the
   names of the memory, and have to come before the rules that would take
   them. Compare both after an update of esp-hal. The place is before
   `.rwtext.wifi`, after which the length of all this is taken. A name that
   fits nothing is no error: look at the size of `.rwtext.scope` after an
   update of embassy or esp-hal. */
INCLUDE "esp_hal_config.x"
INCLUDE "memory.x"
INCLUDE "alias.x"

SECTIONS
{
  .rwtext.scope : ALIGN(4)
  {
    /* The interrupt of the USB host. */
    *(.literal.*otg_fs_host_interrupt* .text.*otg_fs_host_interrupt*)
    /* The task, and the transfers. */
    *(.literal.*hantek2xx2_wifi3usb5serve* .text.*hantek2xx2_wifi3usb5serve*)
    *(.literal.*TaskStorage*hantek2xx2_wifi3usb*4poll* .text.*TaskStorage*hantek2xx2_wifi3usb*4poll*)
    *(.literal.*embassy_usb4host*21wait_for_device_event* .text.*embassy_usb4host*21wait_for_device_event*)
    *(.literal.*NtB*_7Channel*4pipe4Bulk* .text.*NtB*_7Channel*4pipe4Bulk*)
    *(.literal.*15classify_events* .text.*15classify_events*)
    *(.literal.*synopsys_otg4host11queue_space* .text.*synopsys_otg4host11queue_space*)
    /* What they wait with, and what runs them. */
    *(.literal.*embassy_sync9waitqueue* .text.*embassy_sync9waitqueue*)
    *(.literal.*embassy_sync4pipe* .text.*embassy_sync4pipe*)
    *(.literal.*embassy_executor3raw5waker* .text.*embassy_executor3raw5waker*)
    *(.literal.*esp_rtos7embassy* .text.*esp_rtos7embassy*)
    . = ALIGN(4);
  } > RWTEXT
}
INSERT AFTER .rwtext;

INCLUDE "esp32s3.x"
INCLUDE "hal-defaults.x"
INCLUDE "esp_idf_boot.x"
