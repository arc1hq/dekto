import { DateCalendar, DatePicker, Text, View } from "@dekto/core";
import { type ReactNode, useState } from "react";
import { accents, Card, useStyles } from "../kit.js";

export function DatePickerSection(): ReactNode {
  const styles = useStyles();
  const [due, setDue] = useState("2026-11-17");
  const [small, setSmall] = useState("2026-11-17");
  const [bounded, setBounded] = useState("2026-03-19");
  const [trip, setTrip] = useState("2026-07-01");
  const [meeting, setMeeting] = useState("2026-11-20");
  const [day, setDay] = useState("2026-11-17");
  return (
    <Card number={42} title="DatePicker" accent={accents.controls}>
      <Text style={styles.caption}>
        A native date field: click or Tab to a segment, type digits or press Up
        and Down. Each value below is the ISO date JS last received.
      </Text>
      <View style={styles.row}>
        <DatePicker
          value={due}
          onChange={setDue}
          accessibilityLabel="Due date"
        />
        <Text style={styles.stepperReadout}>{`Due: ${due}`}</Text>
      </View>
      <View style={styles.row}>
        <DatePicker
          value={small}
          onChange={setSmall}
          style={{ fontSize: 11 }}
          accessibilityLabel="Small date"
        />
        <Text style={styles.stepperReadout}>{`Small: ${small}`}</Text>
      </View>
      <View style={styles.row}>
        <DatePicker
          value={bounded}
          onChange={setBounded}
          minimumDate="2026-03-10"
          maximumDate="2026-03-20"
          accessibilityLabel="Bounded date"
        />
        <Text style={styles.stepperReadout}>{`Bounded: ${bounded}`}</Text>
      </View>
      <Text style={styles.caption}>
        11 pt above; March 10 to 20 here, where an arrow at a bound does nothing
        and never dims.
      </Text>
      <View style={styles.row}>
        <DatePicker
          display="field"
          defaultValue="2026-07-01"
          minimumDate="2026-06-01"
          maximumDate="2026-08-31"
          onChange={setTrip}
          accessibilityLabel="Trip start"
        />
        <Text style={styles.stepperReadout}>{`Trip: ${trip}`}</Text>
      </View>
      <Text style={styles.caption}>No arrows; June to August only.</Text>
      <View style={styles.row}>
        <DatePicker
          defaultValue="2026-01-01"
          disabled
          accessibilityLabel="Locked date"
        />
        <Text style={styles.caption}>Disabled</Text>
      </View>
      <View style={styles.row}>
        <DatePicker
          calendarOverlay
          value={meeting}
          onChange={setMeeting}
          accessibilityLabel="Meeting"
        />
        <Text style={styles.stepperReadout}>{`Meeting: ${meeting}`}</Text>
      </View>
      <Text style={styles.caption}>
        A click opens the calendar and Return opens or closes it; a day click
        sets the date and keeps it open; Escape or a click outside closes it.
      </Text>
      <Text style={styles.stepperReadout}>{`Day: ${day}`}</Text>
      <DateCalendar
        value={day}
        onChange={setDay}
        minimumDate="2026-01-01"
        maximumDate="2026-12-31"
        accessibilityLabel="Day"
      />
      <Text style={styles.caption}>
        Arrows move a day or a week; 2026 only.
      </Text>
    </Card>
  );
}
