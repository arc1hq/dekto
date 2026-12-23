import { List, Modal, Picker, Text, View } from "@dekto/core";
import { type ReactNode, useState } from "react";
import { accents, Card, MenuTrigger, useStyles } from "../kit.js";
import { sizeChoices } from "../size-choices.js";

// ISO 3166-1 territories (tzdb), plus Kosovo, for a repeatable 250-choice specimen.
const pickerCountries = [
  "Afghanistan",
  "Albania",
  "Algeria",
  "Andorra",
  "Angola",
  "Anguilla",
  "Antarctica",
  "Antigua & Barbuda",
  "Argentina",
  "Armenia",
  "Aruba",
  "Australia",
  "Austria",
  "Azerbaijan",
  "Bahamas",
  "Bahrain",
  "Bangladesh",
  "Barbados",
  "Belarus",
  "Belgium",
  "Belize",
  "Benin",
  "Bermuda",
  "Bhutan",
  "Bolivia",
  "Bosnia & Herzegovina",
  "Botswana",
  "Bouvet Island",
  "Brazil",
  "Britain (UK)",
  "British Indian Ocean Territory",
  "Brunei",
  "Bulgaria",
  "Burkina Faso",
  "Burundi",
  "Cambodia",
  "Cameroon",
  "Canada",
  "Cape Verde",
  "Caribbean NL",
  "Cayman Islands",
  "Central African Rep.",
  "Chad",
  "Chile",
  "China",
  "Christmas Island",
  "Cocos (Keeling) Islands",
  "Colombia",
  "Comoros",
  "Congo (Dem. Rep.)",
  "Congo (Rep.)",
  "Cook Islands",
  "Costa Rica",
  "Croatia",
  "Cuba",
  "Curaçao",
  "Cyprus",
  "Czech Republic",
  "Côte d’Ivoire",
  "Denmark",
  "Djibouti",
  "Dominica",
  "Dominican Republic",
  "East Timor",
  "Ecuador",
  "Egypt",
  "El Salvador",
  "Equatorial Guinea",
  "Eritrea",
  "Estonia",
  "Eswatini (Swaziland)",
  "Ethiopia",
  "Falkland Islands",
  "Faroe Islands",
  "Fiji",
  "Finland",
  "France",
  "French Guiana",
  "French Polynesia",
  "French S. Terr.",
  "Gabon",
  "Gambia",
  "Georgia",
  "Germany",
  "Ghana",
  "Gibraltar",
  "Greece",
  "Greenland",
  "Grenada",
  "Guadeloupe",
  "Guam",
  "Guatemala",
  "Guernsey",
  "Guinea",
  "Guinea-Bissau",
  "Guyana",
  "Haiti",
  "Heard Island & McDonald Islands",
  "Honduras",
  "Hong Kong",
  "Hungary",
  "Iceland",
  "India",
  "Indonesia",
  "Iran",
  "Iraq",
  "Ireland",
  "Isle of Man",
  "Israel",
  "Italy",
  "Jamaica",
  "Japan",
  "Jersey",
  "Jordan",
  "Kazakhstan",
  "Kenya",
  "Kiribati",
  "Korea (North)",
  "Korea (South)",
  "Kosovo",
  "Kuwait",
  "Kyrgyzstan",
  "Laos",
  "Latvia",
  "Lebanon",
  "Lesotho",
  "Liberia",
  "Libya",
  "Liechtenstein",
  "Lithuania",
  "Luxembourg",
  "Macau",
  "Madagascar",
  "Malawi",
  "Malaysia",
  "Maldives",
  "Mali",
  "Malta",
  "Marshall Islands",
  "Martinique",
  "Mauritania",
  "Mauritius",
  "Mayotte",
  "Mexico",
  "Micronesia",
  "Moldova",
  "Monaco",
  "Mongolia",
  "Montenegro",
  "Montserrat",
  "Morocco",
  "Mozambique",
  "Myanmar (Burma)",
  "Namibia",
  "Nauru",
  "Nepal",
  "Netherlands",
  "New Caledonia",
  "New Zealand",
  "Nicaragua",
  "Niger",
  "Nigeria",
  "Niue",
  "Norfolk Island",
  "North Macedonia",
  "Northern Mariana Islands",
  "Norway",
  "Oman",
  "Pakistan",
  "Palau",
  "Palestine",
  "Panama",
  "Papua New Guinea",
  "Paraguay",
  "Peru",
  "Philippines",
  "Pitcairn",
  "Poland",
  "Portugal",
  "Puerto Rico",
  "Qatar",
  "Romania",
  "Russia",
  "Rwanda",
  "Réunion",
  "Samoa (American)",
  "Samoa (western)",
  "San Marino",
  "Sao Tome & Principe",
  "Saudi Arabia",
  "Senegal",
  "Serbia",
  "Seychelles",
  "Sierra Leone",
  "Singapore",
  "Slovakia",
  "Slovenia",
  "Solomon Islands",
  "Somalia",
  "South Africa",
  "South Georgia & the South Sandwich Islands",
  "South Sudan",
  "Spain",
  "Sri Lanka",
  "St Barthelemy",
  "St Helena",
  "St Kitts & Nevis",
  "St Lucia",
  "St Maarten (Dutch)",
  "St Martin (French)",
  "St Pierre & Miquelon",
  "St Vincent",
  "Sudan",
  "Suriname",
  "Svalbard & Jan Mayen",
  "Sweden",
  "Switzerland",
  "Syria",
  "Taiwan",
  "Tajikistan",
  "Tanzania",
  "Thailand",
  "Togo",
  "Tokelau",
  "Tonga",
  "Trinidad & Tobago",
  "Tunisia",
  "Turkey",
  "Turkmenistan",
  "Turks & Caicos Is",
  "Tuvalu",
  "US minor outlying islands",
  "Uganda",
  "Ukraine",
  "United Arab Emirates",
  "United States",
  "Uruguay",
  "Uzbekistan",
  "Vanuatu",
  "Vatican City",
  "Venezuela",
  "Vietnam",
  "Virgin Islands (UK)",
  "Virgin Islands (US)",
  "Wallis & Futuna",
  "Western Sahara",
  "Yemen",
  "Zambia",
  "Zimbabwe",
  "Åland Islands",
];
const pickerListRows = ["First row", "Second row", "Third row"];

const countryChoices = pickerCountries.map((name) => (
  <Picker.Item key={name} label={name} value={name} />
));

export function PickersSection(): ReactNode {
  const styles = useStyles();
  const [size, setSize] = useState<string | number>("Medium");
  const [placeholder, setPlaceholder] = useState<string | number>("");
  const [country, setCountry] = useState<string | number>("Japan");
  const [dialogValue, setDialogValue] = useState<string | number>("Medium");
  const [rowValue, setRowValue] = useState<string | number>("Medium");
  const [dialog, setDialog] = useState(false);
  return (
    <Card number={19} title="Pickers" accent={accents.focus}>
      <Text style={styles.caption}>
        Space, Enter, Up or Down opens; native arrows, Home/End and type-ahead
        navigate. Escape cancels.
      </Text>
      <Picker
        accessibilityLabel="Size"
        accessibilityHint="Sets the print size"
        selectedValue={size}
        onValueChange={setSize}
      >
        {sizeChoices}
      </Picker>
      <Text>{`selected: size ${size}`}</Text>
      <Picker
        accessibilityLabel="Disabled size"
        enabled={false}
        selectedValue="Medium"
      >
        {sizeChoices}
      </Picker>
      <Text>selected: disabled Medium</Text>
      <Picker
        accessibilityLabel="Optional size"
        placeholder="Choose a size"
        selectedValue={placeholder}
        onValueChange={setPlaceholder}
      >
        {sizeChoices}
      </Picker>
      <Text>{`selected: optional ${placeholder || "none"}`}</Text>
      <Picker
        accessibilityLabel="Country"
        selectedValue={country}
        onValueChange={setCountry}
      >
        {countryChoices}
      </Picker>
      <Text>{`selected: country ${country}`}</Text>
      <List
        data={pickerListRows}
        itemExtent={60}
        style={{ height: 120 }}
        keyExtractor={(item) => item}
        renderItem={({ item }) => (
          <View style={{ height: 60 }}>
            <Text>{item}</Text>
            <Picker
              accessibilityLabel={`List size ${item}`}
              selectedValue={rowValue}
              onValueChange={setRowValue}
            >
              {sizeChoices}
            </Picker>
          </View>
        )}
      />
      <Text>{`selected: list ${rowValue}`}</Text>
      <MenuTrigger label="Open picker dialog" onOpen={() => setDialog(true)} />
      <Text>{`selected: dialog ${dialogValue}`}</Text>
      {dialog && (
        <Modal
          transparent
          accessibilityLabel="Picker test dialog"
          onRequestClose={() => setDialog(false)}
        >
          <View
            style={{
              flexGrow: 1,
              justifyContent: "center",
              alignItems: "center",
              backgroundColor: "#00000066",
            }}
          >
            <View
              style={[
                {
                  width: 320,
                  padding: 20,
                  gap: 12,
                  borderRadius: 8,
                },
                styles.dialog,
              ]}
            >
              <Text>Picker inside a dialog</Text>
              <Picker
                accessibilityLabel="Dialog size"
                selectedValue={dialogValue}
                onValueChange={setDialogValue}
              >
                {sizeChoices}
              </Picker>
              <Text>{`selected: dialog ${dialogValue}`}</Text>
              <MenuTrigger
                label="Close picker dialog"
                onOpen={() => setDialog(false)}
              />
            </View>
          </View>
        </Modal>
      )}
    </Card>
  );
}
