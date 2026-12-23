import { render, ScrollView, Text, View } from "@dekto/core";
import type { ReactNode } from "react";
import { ActivitySection } from "./cards/activity.js";
import { AlertSection } from "./cards/alert.js";
import { AppearanceSection } from "./cards/appearance.js";
import { BoxSection } from "./cards/box.js";
import { ButtonSection } from "./cards/button.js";
import { ComboBoxSection } from "./cards/combo-box.js";
import { ControlsSection } from "./cards/controls.js";
import { DatePickerSection } from "./cards/date-picker.js";
import { DisclosureSection } from "./cards/disclosure.js";
import { FileDropSection } from "./cards/file-drop.js";
import { FilesSection } from "./cards/files.js";
import { FlexSection } from "./cards/flex.js";
import { FocusSection } from "./cards/focus.js";
import { FontsSection } from "./cards/fonts.js";
import { HiddenSection } from "./cards/hidden.js";
import { HostApisSection } from "./cards/host-apis.js";
import { HoverSection } from "./cards/hover.js";
import { ListSection } from "./cards/list.js";
import { ListScrollingSection } from "./cards/list-scrolling.js";
import { LooksSection } from "./cards/looks.js";
import { MenuBarSection } from "./cards/menu-bar.js";
import { MenusSection } from "./cards/menus.js";
import { MultilineSection } from "./cards/multiline.js";
import { NativeListSection } from "./cards/native-list.js";
import { NetworkSection } from "./cards/network.js";
import { NotificationsSection } from "./cards/notifications.js";
import { OpacitySection } from "./cards/opacity.js";
import { OutlineSection } from "./cards/outline.js";
import { PaintSection } from "./cards/paint.js";
import { PasswordSection } from "./cards/password.js";
import { PickersSection } from "./cards/pickers.js";
import { PopoverSection } from "./cards/popover.js";
import { PressSection } from "./cards/press.js";
import { ProgressSection } from "./cards/progress.js";
import { RefsSection } from "./cards/refs.js";
import { ReorderSection } from "./cards/reorder.js";
import { ScrollSection } from "./cards/scroll.js";
import { SearchSection } from "./cards/search.js";
import { SectionListSection } from "./cards/section-list.js";
import { SegmentsSection } from "./cards/segments.js";
import { SelectableTextSection } from "./cards/selectable-text.js";
import { SelectionSection } from "./cards/selection.js";
import { SheetSection } from "./cards/sheet.js";
import { SizingSection } from "./cards/sizing.js";
import { SplitViewSection } from "./cards/split-view.js";
import { StatusItemSection } from "./cards/status-item.js";
import { StepperSection } from "./cards/stepper.js";
import { TableSection } from "./cards/table.js";
import { TabsSection } from "./cards/tabs.js";
import { TextSection } from "./cards/text.js";
import { TooltipsSection } from "./cards/tooltips.js";
import { UnsavedChangesSection } from "./cards/unsaved-changes.js";
import { WebSocketSection } from "./cards/web-socket.js";
import { WindowsSection } from "./cards/windows.js";
import { GalleryToolbar } from "./gallery-toolbar.js";
import { useStacked, useStyles } from "./kit.js";

/**
 * The page's card columns, side by side or stacked (`useStacked`). A resize rerenders
 * the columns only when it crosses the breakpoint, and crossing it restyles four
 * Views: the cards are the same elements under the same parents, so none remounts or
 * loses its state.
 */
function Columns(props: {
  left: ReactNode;
  middle: ReactNode;
  right: ReactNode;
}): ReactNode {
  const styles = useStyles();
  const narrow = useStacked();
  const column = narrow ? styles.stackedColumn : styles.column;
  return (
    <View style={narrow ? styles.stackedColumns : styles.columns}>
      <View style={column}>{props.left}</View>
      <View style={column}>{props.middle}</View>
      <View style={column}>{props.right}</View>
    </View>
  );
}

// No hook here: a colour scheme change rerenders the bar, never the card page.
function Gallery(): ReactNode {
  return (
    <>
      <GalleryToolbar />
      <GalleryPage />
    </>
  );
}

function GalleryPage(): ReactNode {
  const styles = useStyles();
  return (
    <ScrollView style={{ flexGrow: 1 }} contentContainerStyle={styles.page}>
      <View style={styles.header}>
        <Text style={styles.title}>Dekto gallery</Text>
        <Text style={styles.subtitle}>
          Every style field, nested text, press targets, hidden toggling, a
          large scrolling list, nested scroll views and native hover, press and
          cursor styles. The page scrolls too.
        </Text>
      </View>
      <Columns
        left={
          <>
            <AppearanceSection />
            <FlexSection />
            <BoxSection />
            <SizingSection />
            <HoverSection />
            <MultilineSection />
            <SelectableTextSection />
            <SegmentsSection />
            <FileDropSection />
            <PopoverSection />
            <DisclosureSection />
            <TabsSection />
            <NetworkSection />
            <WindowsSection />
            <FontsSection />
            <StatusItemSection />
            <PasswordSection />
            <WebSocketSection />
            <LooksSection />
          </>
        }
        middle={
          <>
            <PaintSection />
            <OpacitySection />
            <TextSection />
            <ScrollSection />
            <ControlsSection />
            <ActivitySection />
            <ProgressSection />
            <AlertSection />
            <SheetSection />
            <ButtonSection />
            <HostApisSection />
            <ReorderSection />
            <StepperSection />
            <ComboBoxSection />
            <DatePickerSection />
            <NotificationsSection />
            <FilesSection />
            <UnsavedChangesSection />
          </>
        }
        right={
          <>
            <PressSection />
            <HiddenSection />
            <ListSection />
            <FocusSection />
            <NativeListSection />
            <SectionListSection />
            <ListScrollingSection />
            <MenusSection />
            <PickersSection />
            <MenuBarSection />
            <TooltipsSection />
            <SelectionSection />
            <SearchSection />
            <SplitViewSection />
            <OutlineSection />
            <RefsSection />
            <TableSection />
          </>
        }
      />
    </ScrollView>
  );
}

render(<Gallery />);
