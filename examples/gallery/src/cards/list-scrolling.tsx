import { type ReactNode, useRef, useState } from "react";
import {
  List,
  type ListHandle,
  Button as NativeButton,
  ScrollView,
  type Section,
  SectionList,
  type SectionListHandle,
  Text,
  View,
} from "tansy";
import { accents, Card, lightStyles, useStyles } from "../kit.js";
import { hundredThousandRows, sectionKey } from "../rows.js";
import { blockJs } from "../stall.js";

const scrollSectionItems = Array.from({ length: 12 }, (_, index) => index);
const scrollSections: readonly Section<number>[] = ["One", "Two", "Three"].map(
  (key) => ({ key, data: scrollSectionItems }),
);
const initialMessages = Array.from(
  { length: 12 },
  (_, index) =>
    `Message ${index + 1}${index % 3 === 0 ? " — a longer message with extra room to demonstrate measured rows." : ""}`,
);

export function ListScrollingSection(): ReactNode {
  const styles = useStyles();
  const list = useRef<ListHandle>(null);
  const chat = useRef<ListHandle>(null);
  const sectionList = useRef<SectionListHandle>(null);
  const [lastAction, setLastAction] = useState("Ready");
  const [messages, setMessages] = useState(initialMessages);
  return (
    <Card number={23} title="List scrolling" accent={accents.scroll}>
      <Text style={styles.caption}>
        100,000 windowed rows. Jumps keep focus on the button; unmounted rows
        show native placeholders until JS supplies them.
      </Text>
      <NativeButton
        title="Top"
        onPress={() => {
          list.current?.scrollToIndex({ index: 0 });
          setLastAction("Top");
        }}
      />
      <NativeButton
        title="Row 50,000 centred"
        onPress={() => {
          list.current?.scrollToIndex({ index: 50_000, viewPosition: 0.5 });
          setLastAction("Row 50,000 centred");
        }}
      />
      <View style={styles.row}>
        <NativeButton
          title="End"
          onPress={() => {
            list.current?.scrollToEnd();
            setLastAction("End");
          }}
        />
        <NativeButton
          title="Offset 1,000 pt"
          onPress={() => {
            list.current?.scrollToOffset({ offset: 1_000 });
            setLastAction("Offset 1,000 pt");
          }}
        />
      </View>
      <List
        ref={list}
        data={hundredThousandRows}
        windowed
        itemExtent={30}
        keyExtractor={sectionKey}
        style={{ height: 180, borderWidth: 1, borderColor: accents.scroll }}
        renderItem={({ item }) => (
          <View
            style={{
              height: 30,
              paddingHorizontal: 6,
              justifyContent: "center",
            }}
          >
            <Text style={styles.listText}>{`Row ${item}`}</Text>
          </View>
        )}
      />
      <Text style={styles.caption}>
        Block JS, then wheel quickly to see placeholders.
      </Text>
      <NativeButton
        title="Block JS 2 s"
        color="#e03131"
        onPress={() => {
          blockJs(2_000);
          setLastAction("Blocked JS for 2 s");
        }}
      />
      <Text style={styles.caption}>
        Measured chat · Send appends and follows in one commit.
      </Text>
      <List
        ref={chat}
        data={messages}
        estimatedItemExtent={40}
        keyExtractor={(message) => message}
        style={{ height: 140, borderWidth: 1, borderColor: accents.scroll }}
        renderItem={({ item }) => (
          <View style={{ padding: 8, backgroundColor: "#ebfbee" }}>
            <Text style={lightStyles.listText}>{item}</Text>
          </View>
        )}
      />
      <NativeButton
        title="Send"
        onPress={() => {
          setMessages((previous) => [
            ...previous,
            `Message ${previous.length + 1}`,
          ]);
          chat.current?.scrollToEnd();
          setLastAction("Send · appended and followed");
        }}
      />
      <Text style={styles.caption}>
        Pick a section · first item clears the sticky header.
      </Text>
      {/* Three buttons that cannot shrink, in a row that cannot wrap: a narrow
          card scrolls them sideways. */}
      <ScrollView horizontal contentContainerStyle={styles.row}>
        {scrollSections.map((section, sectionIndex) => (
          <NativeButton
            key={section.key}
            title={`Section ${section.key}`}
            onPress={() => {
              sectionList.current?.scrollToLocation({
                sectionIndex,
                itemIndex: 0,
              });
              setLastAction(`Section ${section.key}`);
            }}
          />
        ))}
      </ScrollView>
      <SectionList
        ref={sectionList}
        sections={scrollSections}
        itemExtent={30}
        stickySectionHeadersEnabled
        keyExtractor={sectionKey}
        style={{ height: 150, borderWidth: 1, borderColor: accents.sections }}
        renderSectionHeader={({ section }) => (
          <View
            style={{
              height: 30,
              paddingHorizontal: 6,
              justifyContent: "center",
              backgroundColor: "#dbe4ff",
            }}
          >
            <Text style={lightStyles.listText}>{`Section ${section.key}`}</Text>
          </View>
        )}
        renderItem={({ item, section }) => (
          <View
            style={{
              height: 30,
              paddingHorizontal: 6,
              justifyContent: "center",
            }}
          >
            <Text
              style={styles.listText}
            >{`${section.key} · Item ${item}`}</Text>
          </View>
        )}
      />
      <Text style={styles.caption}>{`Last action: ${lastAction}`}</Text>
    </Card>
  );
}
