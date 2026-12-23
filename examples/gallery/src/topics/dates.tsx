import { DateCalendar, DatePicker, StyleSheet, Text, View } from "@dekto/core";
import { type ReactNode, useState } from "react";
import { Example, Page, Row } from "../kit.js";

const styles = StyleSheet.create({
  booking: { flexDirection: "row", gap: 24, alignItems: "flex-start" },
  // Wider than AppKit's small default, so the days are easy to hit; the columns spread.
  calendar: { width: 224 },
  summary: { flex: 1, gap: 4, paddingTop: 4 },
  heading: { fontWeight: "semibold" },
  note: { color: "secondaryLabel" },
});

function Trip(): ReactNode {
  const [leave, setLeave] = useState("2026-07-10");
  const [back, setBack] = useState("2026-07-17");
  return (
    <>
      <Row label="Departure:">
        <DatePicker
          accessibilityLabel="Departure"
          value={leave}
          onChange={setLeave}
        />
      </Row>
      <Row label="Return:">
        <DatePicker
          accessibilityLabel="Return"
          minimumDate={leave}
          value={back}
          onChange={setBack}
          calendarOverlay
        />
      </Row>
    </>
  );
}

const MONTHS = [
  "January",
  "February",
  "March",
  "April",
  "May",
  "June",
  "July",
  "August",
  "September",
  "October",
  "November",
  "December",
];

/** "2026-07-14" as "14 July". */
function dayAndMonth(iso: string): string {
  const [, month = 1, day = 1] = iso.split("-").map(Number);
  return `${day} ${MONTHS[month - 1] ?? ""}`;
}

function Appointment(): ReactNode {
  const [day, setDay] = useState("2026-07-14");
  return (
    <View style={styles.booking}>
      <DateCalendar
        accessibilityLabel="Appointment day"
        style={styles.calendar}
        minimumDate="2026-07-01"
        maximumDate="2026-08-31"
        value={day}
        onChange={setDay}
      />
      <View style={styles.summary}>
        <Text style={styles.heading}>Dental check-up</Text>
        <Text style={styles.note}>{dayAndMonth(day)} at 10:30</Text>
        <Text style={styles.note}>Open July and August only.</Text>
      </View>
    </View>
  );
}

export function Dates(): ReactNode {
  return (
    <Page
      title="Dates"
      summary="A date field fits in a form; a calendar shows a whole month. Both read and write dates as YYYY-MM-DD."
    >
      <Example title="Date fields, one with a calendar">
        <Trip />
      </Example>
      <Example title="A calendar with a range">
        <Appointment />
      </Example>
    </Page>
  );
}
