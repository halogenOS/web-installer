// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import assert from "node:assert/strict";
import { test } from "node:test";
import { waitForEventLoopTurn } from "../browser_doubles/event_loop.ts";
import {
  BULK_PACKET_SIZE,
  DeviceStep,
  FASTBOOT_INTERFACE_NUMBER,
  OTHER_PHONE,
  PHONE,
  PHONE_ID,
  UsbDeviceDouble,
  UsbSystemDouble,
  adbConfiguration,
  adbPhone,
  fastbootConfiguration,
  fastbootPhone,
} from "../browser_doubles/web_usb.ts";
import { PhoneProblem } from "../wasm/contract_constants.ts";
import {
  ADB_INTERFACE,
  FASTBOOT_INTERFACE,
  PhoneLink,
  PhoneNotReleased,
  PhoneUnavailable,
  PhoneWatch,
  TransferRefused,
  UNNAMED_PHONE_LABEL,
  UsbErrorName,
  UsbTransferStatus,
  browserUsb,
  isPhoneId,
  requestPhone,
  usbAvailable,
  windowUsb,
  type UsbDevice,
  type UsbSystem,
} from "./usb.ts";

function isUnavailableAs(problem: PhoneProblem): (failure: unknown) => failure is PhoneUnavailable {
  return (failure): failure is PhoneUnavailable => failure instanceof PhoneUnavailable && failure.problem === problem;
}

test("a scope has USB when its navigator has a USB system, and only a window can ask for a device", () => {
  const usb = new UsbSystemDouble([]);
  const workerUsb: UsbSystem = {
    getDevices: () => usb.getDevices(),
    addEventListener: (type, listener) => {
      usb.addEventListener(type, listener);
    },
    removeEventListener: (type, listener) => {
      usb.removeEventListener(type, listener);
    },
  };
  assert.equal(usbAvailable({ navigator: {} }), false);
  assert.equal(usbAvailable({ navigator: { usb } }), true);
  assert.equal(browserUsb({ navigator: { usb: workerUsb } }), workerUsb);
  assert.equal(windowUsb({ navigator: { usb } }), usb);
  assert.throws(() => windowUsb({ navigator: { usb: workerUsb } }), isUnavailableAs(PhoneProblem.NoWebUsb));
  assert.throws(() => browserUsb({ navigator: {} }), isUnavailableAs(PhoneProblem.NoWebUsb));
});

test("a phone id is vendor and product numbers with a serial number or none", () => {
  assert.equal(isPhoneId(PHONE_ID), true);
  assert.equal(isPhoneId({ ...PHONE_ID, serialNumber: undefined }), true);
  assert.equal(isPhoneId({ ...PHONE_ID, serialNumber: 7 }), false);
  assert.equal(isPhoneId({ vendorId: PHONE.vendorId, serialNumber: undefined }), false);
  assert.equal(isPhoneId(null), false);
});

test("asking for a phone offers devices with a fastboot interface and returns the id and name of the chosen one", async () => {
  const phone = fastbootPhone();
  const adb = new UsbDeviceDouble(OTHER_PHONE, { configurations: [adbConfiguration(1)], configurationValue: 1 });
  const usb = new UsbSystemDouble([adb, phone]);
  let offered: readonly UsbDevice[] = [];
  usb.choose = (devices) => {
    offered = devices;
    return Promise.resolve(phone);
  };
  assert.deepEqual(await requestPhone(usb, FASTBOOT_INTERFACE), { id: PHONE_ID, label: "Pixel" });
  assert.deepEqual(offered, [phone]);
});

test("asking for a phone over adb offers devices with an adb interface", async () => {
  const fastboot = fastbootPhone(OTHER_PHONE);
  const phone = adbPhone();
  const usb = new UsbSystemDouble([fastboot, phone]);
  let offered: readonly UsbDevice[] = [];
  usb.choose = (devices) => {
    offered = devices;
    return Promise.resolve(phone);
  };
  assert.deepEqual(await requestPhone(usb, ADB_INTERFACE), { id: PHONE_ID, label: "Pixel" });
  assert.deepEqual(offered, [phone]);
});

test("a chosen phone without a name gets the label of an unnamed phone", async () => {
  const usb = new UsbSystemDouble([]);
  usb.choose = () => Promise.resolve(fastbootPhone({ ...PHONE, productName: "" }));
  assert.deepEqual(await requestPhone(usb, FASTBOOT_INTERFACE), { id: PHONE_ID, label: UNNAMED_PHONE_LABEL });
});

test("a device chooser closed without a choice chooses no phone", async () => {
  assert.equal(await requestPhone(new UsbSystemDouble([]), FASTBOOT_INTERFACE), undefined);
});

test("a device chooser that the browser forbids means the page has no WebUSB", async () => {
  const usb = new UsbSystemDouble([]);
  usb.choose = () => Promise.reject(new DOMException("USB is blocked.", UsbErrorName.Security));
  await assert.rejects(requestPhone(usb, FASTBOOT_INTERFACE), isUnavailableAs(PhoneProblem.NoWebUsb));
});

test("opening a phone claims the fastboot interface of the device with its ids", async () => {
  const phone = fastbootPhone();
  const other = fastbootPhone(OTHER_PHONE);
  await PhoneLink.open(new UsbSystemDouble([other, phone]), PHONE_ID, FASTBOOT_INTERFACE);
  assert.equal(phone.opened, true);
  assert.deepEqual(phone.claimedInterfaces, [FASTBOOT_INTERFACE_NUMBER]);
  assert.equal(other.opened, false);
});

test("opening a phone without a configuration selects its first one", async () => {
  const phone = new UsbDeviceDouble(PHONE, {
    configurations: [fastbootConfiguration(3, FASTBOOT_INTERFACE_NUMBER), adbConfiguration(4)],
    configurationValue: 0,
  });
  await PhoneLink.open(new UsbSystemDouble([phone]), PHONE_ID, FASTBOOT_INTERFACE);
  assert.equal(phone.configuration?.configurationValue, 3);
  assert.deepEqual(phone.claimedInterfaces, [FASTBOOT_INTERFACE_NUMBER]);
});

test("a phone that is not plugged in is not found", async () => {
  await assert.rejects(PhoneLink.open(new UsbSystemDouble([]), PHONE_ID, FASTBOOT_INTERFACE), isUnavailableAs(PhoneProblem.NotFound));
});

test("a phone whose ids two devices have cannot be told apart", async () => {
  await assert.rejects(
    PhoneLink.open(new UsbSystemDouble([fastbootPhone(), fastbootPhone()]), PHONE_ID, FASTBOOT_INTERFACE),
    isUnavailableAs(PhoneProblem.Several),
  );
});

test("a device without configurations or without a fastboot interface has no interface of the install, and is closed again", async () => {
  const bare = new UsbDeviceDouble(PHONE, { configurations: [], configurationValue: 0 });
  const adb = new UsbDeviceDouble(PHONE, { configurations: [adbConfiguration(1)], configurationValue: 1 });
  for (const device of [bare, adb]) {
    await assert.rejects(
      PhoneLink.open(new UsbSystemDouble([device]), PHONE_ID, FASTBOOT_INTERFACE),
      isUnavailableAs(PhoneProblem.NoInterface),
    );
    assert.equal(device.opened, false);
  }
});

test("a device without an adb interface has none when the adb interface is opened", async () => {
  const phone = fastbootPhone();
  await assert.rejects(
    PhoneLink.open(new UsbSystemDouble([phone]), PHONE_ID, ADB_INTERFACE),
    isUnavailableAs(PhoneProblem.NoInterface),
  );
  assert.equal(phone.opened, false);
});

test("a device the system does not let the browser open is not accessible", async () => {
  for (const refusal of [UsbErrorName.Security, UsbErrorName.Network]) {
    const phone = fastbootPhone();
    phone.refuse(DeviceStep.Open, refusal);
    await assert.rejects(
      PhoneLink.open(new UsbSystemDouble([phone]), PHONE_ID, FASTBOOT_INTERFACE),
      isUnavailableAs(PhoneProblem.NotAccessible),
    );
  }
});

test("a fastboot interface that another program has claimed is busy, and the device is closed again", async () => {
  const phone = fastbootPhone();
  phone.refuse(DeviceStep.ClaimInterface, UsbErrorName.Network);
  await assert.rejects(
    PhoneLink.open(new UsbSystemDouble([phone]), PHONE_ID, FASTBOOT_INTERFACE),
    isUnavailableAs(PhoneProblem.InterfaceBusy),
  );
  assert.equal(phone.opened, false);
});

test("a phone unplugged while it opens is not found", async () => {
  const phone = fastbootPhone();
  phone.refuse(DeviceStep.ClaimInterface, UsbErrorName.NotFound);
  await assert.rejects(PhoneLink.open(new UsbSystemDouble([phone]), PHONE_ID, FASTBOOT_INTERFACE), isUnavailableAs(PhoneProblem.NotFound));
});

test("a send goes to the bulk out endpoint of the fastboot interface", async () => {
  const phone = fastbootPhone();
  const link = await PhoneLink.open(new UsbSystemDouble([phone]), PHONE_ID, FASTBOOT_INTERFACE);
  await link.send(new TextEncoder().encode("getvar:product"));
  assert.deepEqual(
    phone.sent.map(({ bytes }) => new TextDecoder().decode(bytes)),
    ["getvar:product"],
  );
});

test("a fastboot send of whole packets ends without a zero-length packet", async () => {
  const phone = fastbootPhone();
  const link = await PhoneLink.open(new UsbSystemDouble([phone]), PHONE_ID, FASTBOOT_INTERFACE);
  await link.send(new Uint8Array(BULK_PACKET_SIZE));
  assert.deepEqual(phone.sent.map(({ bytes }) => bytes.length), [BULK_PACKET_SIZE]);
});

test("an adb send of whole packets ends with a zero-length packet, and any other send without one", async () => {
  const phone = adbPhone();
  const link = await PhoneLink.open(new UsbSystemDouble([phone]), PHONE_ID, ADB_INTERFACE);
  await link.send(new Uint8Array(2 * BULK_PACKET_SIZE));
  await link.send(new Uint8Array(BULK_PACKET_SIZE + 1));
  assert.deepEqual(phone.sent.map(({ bytes }) => bytes.length), [2 * BULK_PACKET_SIZE, 0, BULK_PACKET_SIZE + 1]);
});

test("a send that the phone stalls is refused", async () => {
  const phone = fastbootPhone();
  const link = await PhoneLink.open(new UsbSystemDouble([phone]), PHONE_ID, FASTBOOT_INTERFACE);
  phone.queueSendResults({ status: UsbTransferStatus.Stall, bytesWritten: 0 });
  await assert.rejects(link.send(new Uint8Array(4)), TransferRefused);
});

test("a send that the phone receives only in part is refused", async () => {
  const phone = fastbootPhone();
  const link = await PhoneLink.open(new UsbSystemDouble([phone]), PHONE_ID, FASTBOOT_INTERFACE);
  phone.queueSendResults({ status: UsbTransferStatus.Ok, bytesWritten: 2 });
  await assert.rejects(link.send(new Uint8Array(4)), (failure) => failure instanceof TransferRefused && /2 of 4 bytes/.test(failure.message));
});

test("a receive asks for at most the limit and skips empty packets until one has bytes", async () => {
  const phone = fastbootPhone();
  const link = await PhoneLink.open(new UsbSystemDouble([phone]), PHONE_ID, FASTBOOT_INTERFACE);
  const reply = new TextEncoder().encode("OKAY");
  phone.queuePackets(
    { status: UsbTransferStatus.Ok },
    { status: UsbTransferStatus.Ok, data: new DataView(new ArrayBuffer(0)) },
    { status: UsbTransferStatus.Ok, data: new DataView(reply.buffer) },
  );
  assert.deepEqual(await link.receive(64), reply);
  assert.deepEqual(phone.receiveLimits, [64, 64, 64]);
});

test("a receive that the phone stalls or babbles is refused", async () => {
  const phone = fastbootPhone();
  const link = await PhoneLink.open(new UsbSystemDouble([phone]), PHONE_ID, FASTBOOT_INTERFACE);
  phone.queuePackets({ status: UsbTransferStatus.Stall }, { status: UsbTransferStatus.Babble });
  await assert.rejects(link.receive(64), TransferRefused);
  await assert.rejects(link.receive(64), TransferRefused);
});

test("closing a link releases the fastboot interface and closes the device", async () => {
  const phone = fastbootPhone();
  const link = await PhoneLink.open(new UsbSystemDouble([phone]), PHONE_ID, FASTBOOT_INTERFACE);
  await link.close();
  assert.deepEqual(phone.claimedInterfaces, []);
  assert.equal(phone.opened, false);
});

test("closing a link of an unplugged phone succeeds", async () => {
  const phone = fastbootPhone();
  const usb = new UsbSystemDouble([phone]);
  const link = await PhoneLink.open(usb, PHONE_ID, FASTBOOT_INTERFACE);
  usb.unplug(phone);
  await link.close();
});

test("an interface the system does not release is reported as not released, and the device is closed anyway", async () => {
  const phone = fastbootPhone();
  const link = await PhoneLink.open(new UsbSystemDouble([phone]), PHONE_ID, FASTBOOT_INTERFACE);
  phone.refuse(DeviceStep.ReleaseInterface, UsbErrorName.Network);
  await assert.rejects(
    link.close(),
    (failure) => failure instanceof PhoneNotReleased && failure.refusal.name === UsbErrorName.Network,
  );
  assert.equal(phone.opened, false);
});

test("a watched phone has returned once it left and came back", async () => {
  const phone = fastbootPhone();
  const usb = new UsbSystemDouble([phone]);
  const watch = PhoneWatch.start(usb, PHONE_ID);
  let returned = false;
  const waiting = watch.returned().then(() => {
    returned = true;
  });
  usb.unplug(phone);
  await waitForEventLoopTurn();
  assert.equal(watch.hasLeft, true);
  assert.equal(returned, false);
  usb.plug(fastbootPhone());
  await waiting;
  await watch.returned();
});

test("a watched phone that never left has not returned when another device comes and goes", async () => {
  const usb = new UsbSystemDouble([fastbootPhone()]);
  const watch = PhoneWatch.start(usb, PHONE_ID);
  let returned = false;
  void watch.returned().then(() => {
    returned = true;
  });
  const other = fastbootPhone(OTHER_PHONE);
  usb.plug(other);
  usb.unplug(other);
  usb.plug(fastbootPhone(OTHER_PHONE));
  await waitForEventLoopTurn();
  assert.equal(watch.hasLeft, false);
  assert.equal(returned, false);
  watch.stop();
});

test("a stopped watch no longer listens to the USB system", () => {
  const usb = new UsbSystemDouble([]);
  const watch = PhoneWatch.start(usb, PHONE_ID);
  assert.notEqual(usb.listenerCount, 0);
  watch.stop();
  assert.equal(usb.listenerCount, 0);
});
