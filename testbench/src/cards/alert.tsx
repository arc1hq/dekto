import { Alert, Text } from "@dekto/core";
import { type ReactNode, useState } from "react";
import { accents, Button, Card } from "../kit.js";

export function AlertSection(): ReactNode {
  const [lastResult, setLastResult] = useState("No alert answered yet");
  const options = {
    onDismiss: () => setLastResult("Dismissed"),
    onError: (error: Error) => setLastResult(`Alert failed: ${error.message}`),
  };
  return (
    <Card number={21} title="Alert" accent={accents.controls}>
      <Button
        label="Info alert"
        onPress={() =>
          Alert.alert(
            "Information",
            "Your changes are saved.",
            [{ text: "OK", onPress: () => setLastResult("Info: OK") }],
            options,
          )
        }
      />
      <Button
        label="Warning alert"
        onPress={() =>
          Alert.alert(
            "Warning",
            "Continue with this action?",
            [
              {
                text: "Continue",
                onPress: () => setLastResult("Warning: Continue"),
              },
              {
                text: "Cancel",
                style: "cancel",
                onPress: () => setLastResult("Warning: Cancel"),
              },
            ],
            { ...options, level: "warning" },
          )
        }
      />
      <Button
        label="Three-button alert"
        onPress={() =>
          Alert.alert(
            "Save changes?",
            "Choose what to do with your draft.",
            [
              { text: "Save", onPress: () => setLastResult("Draft: Save") },
              {
                text: "Discard",
                onPress: () => setLastResult("Draft: Discard"),
              },
              {
                text: "Cancel",
                style: "cancel",
                onPress: () => setLastResult("Draft: Cancel"),
              },
            ],
            options,
          )
        }
      />
      <Text>{`Last result: ${lastResult}`}</Text>
    </Card>
  );
}
